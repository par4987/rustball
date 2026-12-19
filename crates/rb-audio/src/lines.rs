//! Contenido de relato empaquetado, tipado y validado.
//!
//! Los textos viven en `contenido/relatos/*.json` (ver su `README.md`) y se
//! incrustan en el binario con `include_str!`: el relato no lee archivos en
//! runtime ni depende de un parser JSON externo. Este módulo trae un parser
//! mínimo (solo lo que usan esos archivos), los structs tipados del paquete y
//! la validación editorial (placeholders conocidos, sin cifras crudas, sin
//! duplicados, signos balanceados).
//!
//! # Mapeo con el motor
//!
//! `eventos.json` cubre los 14 [`StadiumEvent`] (gol local y visitante, remate
//! al arco y afuera, atajada, falta, offside, tiro libre, córner, penal,
//! amarilla, roja, añadido y final). Cada variante usa solo datos que el evento
//! garantiza: el marcador llega armado en palabras con `{score}` y los nombres
//! con `{home}` / `{away}`.
//!
//! `contexto.json` cubre las categorías de [`crate::NarrativeCategory`] y los
//! cierres de partido según el resultado.
//!
//! # Extendido
//!
//! `extendido.json` trae jugadas que el motor de partido ya produce pero que
//! [`StadiumEvent`] no puede representar sin cambiar el modelo (no tiene
//! variantes para palo, penal errado, cambios, lesiones, gol anulado ni nombres
//! de jugador). En vez de agregarle variantes al enum (rompería los `match`
//! exhaustivos de las otras capas), este módulo expone [`ExtendedEvent`] y
//! [`LineCast`], y [`crate::Commentary::on_extended`] encola el relato cuando
//! quien llama ya resolvió los nombres.
//!
//! | Grupo | Evento del motor (`rb-sim`) | Datos a resolver |
//! |---|---|---|
//! | `kickoff` | `MatchEventKind::Kickoff` | nombres de los dos equipos |
//! | `halftime` | `MatchEventKind::HalfTime` | nombres y marcador |
//! | `woodwork` | `MatchEventKind::Woodwork` | nombre del equipo |
//! | `penalty_missed` | `MatchEventKind::PenaltyMiss` | nombre del equipo |
//! | `disallowed_goal` | `MatchEventKind::GoalDisallowed` | nombre del equipo |
//! | `gol_con_autor_local` / `gol_con_autor_visitante` | `MatchEventKind::Goal` / `PenaltyGoal` | nombre del goleador |
//! | `amarilla_con_jugador` / `roja_con_jugador` | `MatchEventKind::YellowCard` / `RedCard` | nombre del jugador |
//! | `substitution` | `MatchEventKind::Substitution` | nombres del que entra y del que sale |
//! | `injury` | `MatchEventKind::Injury` | nombre del jugador |
//! | `gol_en_contra` | `MatchEventKind::Goal { own_goal: true }` | equipo que la mete y rival |
//!
//! El mapeo `MatchEventKind` -> [`ExtendedEvent`] queda en `rb-app`: rb-audio no
//! depende de rb-sim. Lo único que no se puede mapear sin cambiar el modelo es
//! que [`StadiumEvent`] transporte autor/jugador; el relato extendido lo cubre
//! pasando esos nombres al costado.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::stadium::{MatchResult, Scoreline, StadiumEvent};

/// `eventos.json` incrustado (relato en caliente de los 14 eventos).
const EVENTOS_JSON: &str = include_str!("../../../contenido/relatos/eventos.json");
/// `contexto.json` incrustado (categorías de contexto y cierres).
const CONTEXTO_JSON: &str = include_str!("../../../contenido/relatos/contexto.json");
/// `extendido.json` incrustado (jugadas sin lugar en [`StadiumEvent`]).
const EXTENDIDO_JSON: &str = include_str!("../../../contenido/relatos/extendido.json");

/// Mínimo de variantes por evento que exige la validación.
pub const EVENT_VARIANTS_MIN: usize = 16;

/// Máximo de variantes por evento del paquete.
pub const EVENT_VARIANTS_MAX: usize = 28;

/// Mínimo de variantes por categoría de contexto.
pub const CONTEXT_VARIANTS_MIN: usize = 8;

/// Mínimo de variantes por grupo extendido.
pub const EXTENDED_VARIANTS_MIN: usize = 5;

/// Largo mínimo de una frase del paquete (en caracteres).
const TEXT_MIN_CHARS: usize = 12;

/// Largo máximo de una frase del paquete (en caracteres).
const TEXT_MAX_CHARS: usize = 240;

/// Placeholders que entiende el contrato del paquete.
pub const KNOWN_PLACEHOLDERS: &[&str] = &[
    "home",
    "away",
    "name",
    "rival",
    "score",
    "pct",
    "completed",
    "attempts",
    "fouls",
    "cards",
    "home_fouls",
    "away_fouls",
    "minute",
    "shots",
    "round",
    "round_prefix",
    "table_clause",
    "form",
    "streak_clause",
    "team",
    "player",
    "scorer",
    "player_in",
    "player_out",
];

// ---------------------------------------------------------------------------
// Parser JSON mínimo
// ---------------------------------------------------------------------------

/// Valor JSON (solo lo que usan los archivos del paquete y el manifest de voz).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries
                .iter()
                .find(|(entry_key, _)| entry_key == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    pub(crate) fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Object(entries) => Some(entries),
            _ => None,
        }
    }
}

/// Parser JSON descendente sobre un `&str` ya válido en UTF-8.
pub(crate) struct JsonParser<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> JsonParser<'a> {
    /// Parsea un documento JSON completo.
    pub(crate) fn parse(input: &'a str) -> Result<Json, String> {
        let mut parser = Self { input, pos: 0 };
        let value = parser.value()?;
        parser.skip_ws();
        if parser.pos != input.len() {
            return Err(format!("texto sobrante en la posición {}", parser.pos));
        }
        Ok(value)
    }

    fn bytes(&self) -> &'a [u8] {
        self.input.as_bytes()
    }

    fn skip_ws(&mut self) {
        while matches!(
            self.bytes().get(self.pos),
            Some(b' ' | b'\t' | b'\n' | b'\r')
        ) {
            self.pos += 1;
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        match self.bytes().get(self.pos) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(Json::String),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(byte) => Err(format!(
                "carácter inesperado '{}' en la posición {}",
                *byte as char, self.pos
            )),
            None => Err("fin inesperado del JSON".to_string()),
        }
    }

    fn literal(&mut self, text: &str, value: Json) -> Result<Json, String> {
        if self.input[self.pos..].starts_with(text) {
            self.pos += text.len();
            Ok(value)
        } else {
            Err(format!("se esperaba '{text}' en la posición {}", self.pos))
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.expect(b'{')?;
        let mut entries = Vec::new();
        self.skip_ws();
        if self.bytes().get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(Json::Object(entries));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            self.expect(b':')?;
            let value = self.value()?;
            entries.push((key, value));
            self.skip_ws();
            match self.bytes().get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(entries));
                }
                _ => {
                    return Err(format!(
                        "se esperaba ',' o '}}' en la posición {}",
                        self.pos
                    ))
                }
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes().get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_ws();
            match self.bytes().get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(format!("se esperaba ',' o ']' en la posición {}", self.pos)),
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        while matches!(
            self.bytes().get(self.pos),
            Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
        ) {
            self.pos += 1;
        }
        let text = &self.input[start..self.pos];
        text.parse::<f64>()
            .map(Json::Number)
            .map_err(|_| format!("número inválido: {text}"))
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let start = self.pos;
            while let Some(byte) = self.bytes().get(self.pos) {
                if *byte == b'"' || *byte == b'\\' {
                    break;
                }
                self.pos += 1;
            }
            out.push_str(&self.input[start..self.pos]);
            match self.bytes().get(self.pos) {
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let escape = *self
                        .bytes()
                        .get(self.pos)
                        .ok_or_else(|| "escape sin terminar".to_string())?;
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.hex4()?;
                            let ch = char::from_u32(code)
                                .ok_or_else(|| format!("escape \\u inválido: {code:04x}"))?;
                            out.push(ch);
                        }
                        other => return Err(format!("escape desconocido: \\{}", other as char)),
                    }
                }
                _ => return Err("cadena sin cerrar".to_string()),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let end = self.pos + 4;
        let digits = self
            .input
            .get(self.pos..end)
            .ok_or_else(|| "escape \\u incompleto".to_string())?;
        let code = u32::from_str_radix(digits, 16)
            .map_err(|_| format!("escape \\u inválido: {digits}"))?;
        self.pos = end;
        Ok(code)
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.bytes().get(self.pos) == Some(&byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!(
                "se esperaba '{}' en la posición {}",
                byte as char, self.pos
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// Claves tipadas
// ---------------------------------------------------------------------------

/// Categoría de contexto del paquete (`contexto.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextKey {
    Momentum,
    Possession,
    PassingLow,
    PassingHigh,
    StylePresion,
    StylePosesion,
    StylePelotazo,
    StyleContraataque,
    TournamentRound,
    TournamentTable,
    TournamentForm,
    TournamentStreak,
    Roughness,
    Boredom,
    CierreLocal,
    CierreVisitante,
    CierreEmpate,
}

impl ContextKey {
    /// Cantidad de claves de contexto.
    pub const COUNT: usize = 17;

    /// Todas las claves de contexto.
    pub const ALL: [ContextKey; ContextKey::COUNT] = [
        ContextKey::Momentum,
        ContextKey::Possession,
        ContextKey::PassingLow,
        ContextKey::PassingHigh,
        ContextKey::StylePresion,
        ContextKey::StylePosesion,
        ContextKey::StylePelotazo,
        ContextKey::StyleContraataque,
        ContextKey::TournamentRound,
        ContextKey::TournamentTable,
        ContextKey::TournamentForm,
        ContextKey::TournamentStreak,
        ContextKey::Roughness,
        ContextKey::Boredom,
        ContextKey::CierreLocal,
        ContextKey::CierreVisitante,
        ContextKey::CierreEmpate,
    ];

    /// Clave del JSON.
    pub fn key(self) -> &'static str {
        match self {
            ContextKey::Momentum => "momentum",
            ContextKey::Possession => "possession",
            ContextKey::PassingLow => "passing_low",
            ContextKey::PassingHigh => "passing_high",
            ContextKey::StylePresion => "style_presion",
            ContextKey::StylePosesion => "style_posesion",
            ContextKey::StylePelotazo => "style_pelotazo",
            ContextKey::StyleContraataque => "style_contraataque",
            ContextKey::TournamentRound => "tournament_round",
            ContextKey::TournamentTable => "tournament_table",
            ContextKey::TournamentForm => "tournament_form",
            ContextKey::TournamentStreak => "tournament_streak",
            ContextKey::Roughness => "roughness",
            ContextKey::Boredom => "boredom",
            ContextKey::CierreLocal => "cierre_local",
            ContextKey::CierreVisitante => "cierre_visitante",
            ContextKey::CierreEmpate => "cierre_empate",
        }
    }

    /// Clave a partir del nombre del JSON.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|candidate| candidate.key() == key)
    }
}

/// Jugada extendida del paquete (`extendido.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExtendedEvent {
    Kickoff,
    HalfTime,
    Woodwork,
    PenaltyMissed,
    Substitution,
    Injury,
    DisallowedGoal,
    GoalHome,
    GoalAway,
    YellowCard,
    RedCard,
    OwnGoal,
}

impl ExtendedEvent {
    /// Cantidad de grupos extendidos.
    pub const COUNT: usize = 12;

    /// Todos los grupos extendidos.
    pub const ALL: [ExtendedEvent; ExtendedEvent::COUNT] = [
        ExtendedEvent::Kickoff,
        ExtendedEvent::HalfTime,
        ExtendedEvent::Woodwork,
        ExtendedEvent::PenaltyMissed,
        ExtendedEvent::Substitution,
        ExtendedEvent::Injury,
        ExtendedEvent::DisallowedGoal,
        ExtendedEvent::GoalHome,
        ExtendedEvent::GoalAway,
        ExtendedEvent::YellowCard,
        ExtendedEvent::RedCard,
        ExtendedEvent::OwnGoal,
    ];

    /// Clave del JSON.
    pub fn key(self) -> &'static str {
        match self {
            ExtendedEvent::Kickoff => "kickoff",
            ExtendedEvent::HalfTime => "halftime",
            ExtendedEvent::Woodwork => "woodwork",
            ExtendedEvent::PenaltyMissed => "penalty_missed",
            ExtendedEvent::Substitution => "substitution",
            ExtendedEvent::Injury => "injury",
            ExtendedEvent::DisallowedGoal => "disallowed_goal",
            ExtendedEvent::GoalHome => "gol_con_autor_local",
            ExtendedEvent::GoalAway => "gol_con_autor_visitante",
            ExtendedEvent::YellowCard => "amarilla_con_jugador",
            ExtendedEvent::RedCard => "roja_con_jugador",
            ExtendedEvent::OwnGoal => "gol_en_contra",
        }
    }

    /// Clave a partir del nombre del JSON.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|candidate| candidate.key() == key)
    }

    /// Placeholders que deben venir resueltos para poder relatar el grupo.
    pub fn required(self) -> &'static [&'static str] {
        match self {
            ExtendedEvent::Kickoff => &["home", "away"],
            ExtendedEvent::HalfTime => &["home", "away", "score"],
            ExtendedEvent::Woodwork => &["team"],
            ExtendedEvent::PenaltyMissed => &["team"],
            ExtendedEvent::Substitution => &["team", "player_in", "player_out"],
            ExtendedEvent::Injury => &["team", "player"],
            ExtendedEvent::DisallowedGoal => &["team"],
            ExtendedEvent::GoalHome => &["scorer", "home", "score"],
            ExtendedEvent::GoalAway => &["scorer", "away", "score"],
            ExtendedEvent::YellowCard => &["team", "player"],
            ExtendedEvent::RedCard => &["team", "player"],
            ExtendedEvent::OwnGoal => &["team", "rival", "score"],
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            ExtendedEvent::Kickoff => "Arranque",
            ExtendedEvent::HalfTime => "Entretiempo",
            ExtendedEvent::Woodwork => "Palo",
            ExtendedEvent::PenaltyMissed => "Penal errado",
            ExtendedEvent::Substitution => "Cambio",
            ExtendedEvent::Injury => "Lesión",
            ExtendedEvent::DisallowedGoal => "Gol anulado",
            ExtendedEvent::GoalHome => "Gol con autor local",
            ExtendedEvent::GoalAway => "Gol con autor visitante",
            ExtendedEvent::YellowCard => "Amarilla con jugador",
            ExtendedEvent::RedCard => "Roja con jugador",
            ExtendedEvent::OwnGoal => "Gol en contra",
        }
    }
}

/// Nombres y marcador para completar una línea extendida.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineCast {
    /// Nombre del equipo local.
    pub home: String,
    /// Nombre del equipo visitante.
    pub away: String,
    /// Equipo protagonista de la jugada.
    pub team: String,
    /// El otro equipo.
    pub rival: String,
    /// Jugador de la jugada (tarjeta, lesión...).
    pub player: String,
    /// Autor del gol.
    pub scorer: String,
    /// Jugador que entra.
    pub player_in: String,
    /// Jugador que sale.
    pub player_out: String,
    /// Marcador en el momento de la jugada.
    pub scoreline: Scoreline,
}

impl LineCast {
    /// Datos de un partido entre dos equipos.
    pub fn new(home: impl Into<String>, away: impl Into<String>) -> Self {
        Self {
            home: home.into(),
            away: away.into(),
            ..Self::default()
        }
    }

    /// Carga el equipo protagonista.
    pub fn with_team(mut self, team: impl Into<String>) -> Self {
        self.team = team.into();
        self
    }

    /// Carga el otro equipo.
    pub fn with_rival(mut self, rival: impl Into<String>) -> Self {
        self.rival = rival.into();
        self
    }

    /// Carga el jugador de la jugada.
    pub fn with_player(mut self, player: impl Into<String>) -> Self {
        self.player = player.into();
        self
    }

    /// Carga el autor del gol.
    pub fn with_scorer(mut self, scorer: impl Into<String>) -> Self {
        self.scorer = scorer.into();
        self
    }

    /// Carga el cambio (sale / entra).
    pub fn with_substitution(
        mut self,
        player_out: impl Into<String>,
        player_in: impl Into<String>,
    ) -> Self {
        self.player_out = player_out.into();
        self.player_in = player_in.into();
        self
    }

    /// Carga el marcador.
    pub fn with_scoreline(mut self, scoreline: Scoreline) -> Self {
        self.scoreline = scoreline;
        self
    }
}

// ---------------------------------------------------------------------------
// Structs del paquete
// ---------------------------------------------------------------------------

/// Grupo de frases del paquete con sus placeholders declarados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinePool {
    key: String,
    required: Vec<String>,
    variants: Vec<String>,
}

impl LinePool {
    /// Clave del grupo en el JSON.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Placeholders que el grupo declara disponibles.
    pub fn required(&self) -> &[String] {
        &self.required
    }

    /// Variantes de la frase.
    pub fn variants(&self) -> &[String] {
        &self.variants
    }

    /// Cantidad de variantes.
    pub fn len(&self) -> usize {
        self.variants.len()
    }

    /// ¿No tiene variantes?
    pub fn is_empty(&self) -> bool {
        self.variants.is_empty()
    }
}

/// Paquete completo: eventos, contexto y jugadas extendidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinePack {
    events: Vec<(StadiumEvent, LinePool)>,
    context: Vec<(ContextKey, LinePool)>,
    extended: Vec<(ExtendedEvent, LinePool)>,
}

impl LinePack {
    /// Pool de un evento del estadio.
    pub fn event(&self, event: StadiumEvent) -> Option<&LinePool> {
        self.events
            .iter()
            .find(|(candidate, _)| *candidate == event)
            .map(|(_, pool)| pool)
    }

    /// Pool de una categoría de contexto.
    pub fn context(&self, key: ContextKey) -> Option<&LinePool> {
        self.context
            .iter()
            .find(|(candidate, _)| *candidate == key)
            .map(|(_, pool)| pool)
    }

    /// Pool de un grupo extendido.
    pub fn extended(&self, kind: ExtendedEvent) -> Option<&LinePool> {
        self.extended
            .iter()
            .find(|(candidate, _)| *candidate == kind)
            .map(|(_, pool)| pool)
    }

    /// Todos los pools del paquete (para validar y recorrer).
    pub fn pools(&self) -> impl Iterator<Item = &LinePool> {
        self.events
            .iter()
            .map(|(_, pool)| pool)
            .chain(self.context.iter().map(|(_, pool)| pool))
            .chain(self.extended.iter().map(|(_, pool)| pool))
    }
}

/// Paquete cargado una sola vez desde los JSON incrustados.
pub fn pack() -> &'static LinePack {
    static PACK: OnceLock<LinePack> = OnceLock::new();
    PACK.get_or_init(|| {
        load().unwrap_or_else(|error| panic!("paquete de relato inválido: {error}"))
    })
}

fn load() -> Result<LinePack, String> {
    let eventos =
        JsonParser::parse(EVENTOS_JSON).map_err(|error| format!("eventos.json: {error}"))?;
    let contexto =
        JsonParser::parse(CONTEXTO_JSON).map_err(|error| format!("contexto.json: {error}"))?;
    let extendido =
        JsonParser::parse(EXTENDIDO_JSON).map_err(|error| format!("extendido.json: {error}"))?;
    Ok(LinePack {
        events: parse_events(&eventos)?,
        context: parse_context(&contexto)?,
        extended: parse_extended(&extendido)?,
    })
}

fn parse_events(root: &Json) -> Result<Vec<(StadiumEvent, LinePool)>, String> {
    let entries = root
        .get("claves")
        .and_then(Json::as_object)
        .ok_or_else(|| "eventos.json: falta el objeto 'claves'".to_string())?;
    let mut pools = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        let event = event_from_key(key)
            .ok_or_else(|| format!("eventos.json: evento desconocido '{key}'"))?;
        pools.push((event, parse_pool(key, value)?));
    }
    Ok(pools)
}

fn parse_context(root: &Json) -> Result<Vec<(ContextKey, LinePool)>, String> {
    let entries = root
        .get("categorias")
        .and_then(Json::as_object)
        .ok_or_else(|| "contexto.json: falta el objeto 'categorias'".to_string())?;
    let mut pools = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        let context = ContextKey::from_key(key)
            .ok_or_else(|| format!("contexto.json: categoría desconocida '{key}'"))?;
        pools.push((context, parse_pool(key, value)?));
    }
    Ok(pools)
}

fn parse_extended(root: &Json) -> Result<Vec<(ExtendedEvent, LinePool)>, String> {
    let entries = root
        .get("grupos")
        .and_then(Json::as_object)
        .ok_or_else(|| "extendido.json: falta el objeto 'grupos'".to_string())?;
    let mut pools = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        let kind = ExtendedEvent::from_key(key)
            .ok_or_else(|| format!("extendido.json: grupo desconocido '{key}'"))?;
        pools.push((kind, parse_pool(key, value)?));
    }
    Ok(pools)
}

fn parse_pool(key: &str, value: &Json) -> Result<LinePool, String> {
    let required = match value.get("requiere") {
        Some(Json::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{key}: 'requiere[{index}]' no es texto"))
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(format!("{key}: 'requiere' no es una lista")),
        None => Vec::new(),
    };
    let variants = value
        .get("variantes")
        .and_then(Json::as_array)
        .ok_or_else(|| format!("{key}: falta la lista 'variantes'"))?;
    let variants = variants
        .iter()
        .enumerate()
        .map(|(index, item)| {
            item.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("{key}: 'variantes[{index}]' no es texto"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(LinePool {
        key: key.to_string(),
        required,
        variants,
    })
}

/// Clave JSON de un evento del estadio.
fn event_key(event: StadiumEvent) -> &'static str {
    match event {
        StadiumEvent::Goal { home: true } => "goal_home",
        StadiumEvent::Goal { home: false } => "goal_away",
        StadiumEvent::Shot { on_target: true } => "shot_on_target",
        StadiumEvent::Shot { on_target: false } => "shot_off_target",
        StadiumEvent::Save => "save",
        StadiumEvent::Foul => "foul",
        StadiumEvent::Offside => "offside",
        StadiumEvent::FreeKick => "free_kick",
        StadiumEvent::Corner => "corner",
        StadiumEvent::Penalty => "penalty",
        StadiumEvent::Card { red: false } => "yellow_card",
        StadiumEvent::Card { red: true } => "red_card",
        StadiumEvent::AddedTime => "added_time",
        StadiumEvent::FullTime => "full_time",
    }
}

/// Evento del estadio a partir de la clave JSON.
fn event_from_key(key: &str) -> Option<StadiumEvent> {
    StadiumEvent::ALL
        .iter()
        .copied()
        .find(|event| event_key(*event) == key)
}

// ---------------------------------------------------------------------------
// Acceso y render
// ---------------------------------------------------------------------------

/// Variantes del relato de un evento del estadio.
pub fn event_variants(event: StadiumEvent) -> &'static [String] {
    pack()
        .event(event)
        .map_or(&[], |pool| pool.variants.as_slice())
}

/// Variantes del relato de un evento, con los cierres del final según el
/// resultado.
///
/// El final del partido suma a sus frases propias las del cierre que
/// corresponde (victoria local, visitante o empate), así el relato cierra con
/// el tono del resultado y no siempre con la misma frase.
pub fn event_variants_for(event: StadiumEvent, scoreline: Scoreline) -> Vec<&'static str> {
    let mut variants: Vec<&'static str> =
        event_variants(event).iter().map(String::as_str).collect();
    if event == StadiumEvent::FullTime {
        let key = match scoreline.outcome() {
            MatchResult::HomeWin => ContextKey::CierreLocal,
            MatchResult::Draw => ContextKey::CierreEmpate,
            MatchResult::AwayWin => ContextKey::CierreVisitante,
        };
        variants.extend(context_variants(key).iter().map(String::as_str));
    }
    variants
}

/// Variantes de una categoría de contexto.
pub fn context_variants(key: ContextKey) -> &'static [String] {
    pack()
        .context(key)
        .map_or(&[], |pool| pool.variants.as_slice())
}

/// Variantes de un grupo extendido.
pub fn extended_variants(kind: ExtendedEvent) -> &'static [String] {
    pack()
        .extended(kind)
        .map_or(&[], |pool| pool.variants.as_slice())
}

/// Reemplaza los placeholders `{clave}` de una plantilla por sus valores.
///
/// Un placeholder sin valor se deja tal cual: la validación del paquete
/// garantiza que todos los usados son conocidos, y los tests avisan si a una
/// integración le faltó completar alguno.
pub fn render(template: &str, fields: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match fields.iter().find(|(key, _)| *key == name) {
                    Some((_, value)) => out.push_str(value),
                    None => {
                        out.push_str(&rest[open..open + close + 2]);
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Placeholders `{clave}` que usa una plantilla, en orden de aparición.
pub fn placeholders(template: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        found.push(&after[..close]);
        rest = &after[close + 1..];
    }
    found
}

/// Relato extendido de una jugada, con los nombres ya resueltos.
///
/// Devuelve `None` si al grupo le falta algún dato obligatorio
/// ([`ExtendedEvent::required`]) o si no hay variantes cargadas.
pub fn extended_phrase(kind: ExtendedEvent, variant: usize, cast: &LineCast) -> Option<String> {
    let variants = extended_variants(kind);
    if variants.is_empty() {
        return None;
    }
    let score = crate::numbers::scoreline_to_words(cast.scoreline);
    let field = |name: &str| -> Option<&str> {
        match name {
            "home" => Some(cast.home.as_str()),
            "away" => Some(cast.away.as_str()),
            "team" => Some(cast.team.as_str()),
            "rival" => Some(cast.rival.as_str()),
            "player" => Some(cast.player.as_str()),
            "scorer" => Some(cast.scorer.as_str()),
            "player_in" => Some(cast.player_in.as_str()),
            "player_out" => Some(cast.player_out.as_str()),
            "score" => Some(score.as_str()),
            _ => None,
        }
    };
    for required in kind.required() {
        if field(required).map_or(true, str::is_empty) {
            return None;
        }
    }
    let fields: Vec<(&str, &str)> = KNOWN_PLACEHOLDERS
        .iter()
        .filter_map(|name| field(name).map(|value| (*name, value)))
        .collect();
    Some(render(&variants[variant % variants.len()], &fields))
}

// ---------------------------------------------------------------------------
// Validación
// ---------------------------------------------------------------------------

/// Valida el paquete incrustado.
///
/// Devuelve `Ok(())` si el contenido respeta el contrato editorial y la lista
/// de problemas en caso contrario.
pub fn validate() -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let pack = pack();

    if pack.events.len() != StadiumEvent::COUNT {
        errors.push(format!(
            "eventos: {} grupos para {} eventos",
            pack.events.len(),
            StadiumEvent::COUNT
        ));
    }
    if pack.context.len() != ContextKey::COUNT {
        errors.push(format!(
            "contexto: {} grupos para {} claves",
            pack.context.len(),
            ContextKey::COUNT
        ));
    }
    if pack.extended.len() != ExtendedEvent::COUNT {
        errors.push(format!(
            "extendido: {} grupos para {} eventos",
            pack.extended.len(),
            ExtendedEvent::COUNT
        ));
    }

    for event in StadiumEvent::ALL {
        match pack.event(event) {
            Some(pool) => {
                if !(EVENT_VARIANTS_MIN..=EVENT_VARIANTS_MAX).contains(&pool.len()) {
                    errors.push(format!(
                        "{}: {} variantes fuera de {}..={}",
                        pool.key(),
                        pool.len(),
                        EVENT_VARIANTS_MIN,
                        EVENT_VARIANTS_MAX
                    ));
                }
                validate_pool(pool, &mut errors);
            }
            None => errors.push(format!("falta el pool del evento {}", event.label())),
        }
    }
    for key in ContextKey::ALL {
        match pack.context(key) {
            Some(pool) => {
                if pool.len() < CONTEXT_VARIANTS_MIN {
                    errors.push(format!(
                        "{}: {} variantes, mínimo {}",
                        pool.key(),
                        pool.len(),
                        CONTEXT_VARIANTS_MIN
                    ));
                }
                validate_pool(pool, &mut errors);
            }
            None => errors.push(format!("falta el pool de contexto {}", key.key())),
        }
    }
    for kind in ExtendedEvent::ALL {
        match pack.extended(kind) {
            Some(pool) => {
                if pool.len() < EXTENDED_VARIANTS_MIN {
                    errors.push(format!(
                        "{}: {} variantes, mínimo {}",
                        pool.key(),
                        pool.len(),
                        EXTENDED_VARIANTS_MIN
                    ));
                }
                validate_pool(pool, &mut errors);
            }
            None => errors.push(format!("falta el pool extendido {}", kind.key())),
        }
    }

    // Duplicados globales: la misma frase no puede estar en dos grupos.
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for pool in pack.pools() {
        for variant in pool.variants() {
            if let Some(previous) = seen.insert(variant.as_str(), pool.key()) {
                errors.push(format!(
                    "frase duplicada en '{}' y '{}': {variant}",
                    previous,
                    pool.key()
                ));
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn validate_pool(pool: &LinePool, errors: &mut Vec<String>) {
    for required in pool.required() {
        if !KNOWN_PLACEHOLDERS.contains(&required.as_str()) {
            errors.push(format!(
                "{}: placeholder declarado desconocido '{{{required}}}'",
                pool.key()
            ));
        }
    }
    let mut local_seen = std::collections::HashSet::new();
    for (index, variant) in pool.variants().iter().enumerate() {
        let label = format!("{}[{}]", pool.key(), index);
        if variant.trim().is_empty() {
            errors.push(format!("{label}: variante vacía"));
            continue;
        }
        let chars = variant.chars().count();
        if !(TEXT_MIN_CHARS..=TEXT_MAX_CHARS).contains(&chars) {
            errors.push(format!("{label}: {chars} caracteres fuera de rango"));
        }
        if variant.chars().any(|c| c.is_ascii_digit()) {
            errors.push(format!("{label}: tiene cifras crudas: {variant}"));
        }
        if variant.matches('¡').count() != variant.matches('!').count() {
            errors.push(format!("{label}: signos '¡!' desbalanceados: {variant}"));
        }
        if variant.matches('¿').count() != variant.matches('?').count() {
            errors.push(format!("{label}: signos '¿?' desbalanceados: {variant}"));
        }
        if !local_seen.insert(variant.as_str()) {
            errors.push(format!("{label}: variante repetida dentro del grupo"));
        }
        for placeholder in placeholders(variant) {
            if !KNOWN_PLACEHOLDERS.contains(&placeholder) {
                errors.push(format!(
                    "{label}: placeholder desconocido '{{{placeholder}}}'"
                ));
            } else if !pool.required().iter().any(|name| name == placeholder) {
                errors.push(format!(
                    "{label}: usa '{{{placeholder}}}' sin declararlo en 'requiere'"
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_content_loads_and_validates() {
        match validate() {
            Ok(()) => {}
            Err(errors) => panic!("el paquete de relato no valida:\n{}", errors.join("\n")),
        }
    }

    #[test]
    fn every_stadium_event_has_its_pool() {
        for event in StadiumEvent::ALL {
            let variants = event_variants(event);
            assert!(
                variants.len() >= EVENT_VARIANTS_MIN,
                "{event:?} tiene {} variantes",
                variants.len()
            );
            assert!(
                variants.len() <= EVENT_VARIANTS_MAX,
                "{event:?} tiene {} variantes",
                variants.len()
            );
        }
    }

    #[test]
    fn every_context_and_extended_key_has_its_pool() {
        for key in ContextKey::ALL {
            assert!(!context_variants(key).is_empty(), "{key:?} sin variantes");
        }
        for kind in ExtendedEvent::ALL {
            assert!(
                !extended_variants(kind).is_empty(),
                "{kind:?} sin variantes"
            );
        }
    }

    #[test]
    fn json_parser_reads_objects_arrays_and_escapes() {
        let value = JsonParser::parse(
            r#"{"a": [1, true, null], "b": "hola \"mundo\"\n", "c": {"d": -2.5e3}}"#,
        )
        .expect("JSON válido");
        assert_eq!(
            value.get("a").and_then(Json::as_array).map(<[Json]>::len),
            Some(3)
        );
        assert_eq!(
            value.get("b").and_then(Json::as_str),
            Some("hola \"mundo\"\n")
        );
        assert_eq!(
            value.get("c").and_then(|inner| inner.get("d")),
            Some(&Json::Number(-2500.0))
        );
    }

    #[test]
    fn json_parser_rejects_malformed_input() {
        assert!(JsonParser::parse("{").is_err());
        assert!(JsonParser::parse("[1,]").is_err());
        assert!(JsonParser::parse("\"sin cerrar").is_err());
        assert!(JsonParser::parse("{} sobrante").is_err());
    }

    #[test]
    fn render_replaces_known_placeholders_and_keeps_unknown_ones() {
        assert_eq!(
            render(
                "Gol de {home}: {score}.",
                &[("home", "Río Plate"), ("score", "dos a uno")]
            ),
            "Gol de Río Plate: dos a uno."
        );
        assert_eq!(render("sin placeholders", &[]), "sin placeholders");
        assert_eq!(render("{desconocido}", &[("home", "x")]), "{desconocido}");
        assert_eq!(render("texto {", &[]), "texto {");
    }

    #[test]
    fn placeholders_are_listed_in_order() {
        assert_eq!(
            placeholders("¡{name} con {pct}! {name} otra vez"),
            vec!["name", "pct", "name"]
        );
        assert!(placeholders("sin placeholders").is_empty());
        assert!(placeholders("{sin cerrar").is_empty());
    }

    #[test]
    fn every_known_placeholder_renders() {
        let values = [
            "home",
            "away",
            "name",
            "rival",
            "score",
            "pct",
            "completed",
            "attempts",
            "fouls",
            "cards",
            "home_fouls",
            "away_fouls",
            "minute",
            "shots",
            "round",
            "round_prefix",
            "table_clause",
            "form",
            "streak_clause",
            "team",
            "player",
            "scorer",
            "player_in",
            "player_out",
        ];
        assert_eq!(values.len(), KNOWN_PLACEHOLDERS.len());
        let fields: Vec<(&str, &str)> = KNOWN_PLACEHOLDERS.iter().copied().zip(values).collect();
        for (name, value) in &fields {
            assert_eq!(
                render(&format!("x {{{name}}} y"), &fields),
                format!("x {value} y")
            );
        }
    }

    #[test]
    fn full_time_adds_the_closing_of_the_result() {
        let win = event_variants_for(StadiumEvent::FullTime, Scoreline::new(2, 1));
        let draw = event_variants_for(StadiumEvent::FullTime, Scoreline::new(1, 1));
        let loss = event_variants_for(StadiumEvent::FullTime, Scoreline::new(0, 2));
        let base = event_variants(StadiumEvent::FullTime).len();
        assert_eq!(
            win.len(),
            base + context_variants(ContextKey::CierreLocal).len()
        );
        assert_eq!(
            draw.len(),
            base + context_variants(ContextKey::CierreEmpate).len()
        );
        assert_eq!(
            loss.len(),
            base + context_variants(ContextKey::CierreVisitante).len()
        );
        assert_ne!(win, draw);
    }

    #[test]
    fn extended_phrases_fill_the_names_and_ask_for_the_required_ones() {
        let cast = LineCast::new("Río Plate", "Boca del Sur")
            .with_team("Río Plate")
            .with_player("Pérez")
            .with_scoreline(Scoreline::new(1, 0));
        let text = extended_phrase(ExtendedEvent::YellowCard, 0, &cast)
            .expect("la amarilla con jugador se puede relatar");
        assert!(text.contains("Pérez"), "{text}");
        assert!(!text.contains('{'), "{text}");

        let cast = LineCast::new("Río Plate", "Boca del Sur");
        assert_eq!(
            extended_phrase(ExtendedEvent::Substitution, 0, &cast),
            None,
            "sin nombres de jugadores no se inventa el cambio"
        );
    }

    #[test]
    fn extended_phrases_are_deterministic_and_varied() {
        let cast = LineCast::new("Río Plate", "Boca del Sur")
            .with_team("Río Plate")
            .with_rival("Boca del Sur")
            .with_player("Pérez")
            .with_scorer("Gómez")
            .with_substitution("Pérez", "Gómez")
            .with_scoreline(Scoreline::new(2, 1));
        for kind in ExtendedEvent::ALL {
            let mut texts = Vec::new();
            for variant in 0..extended_variants(kind).len() {
                let text = extended_phrase(kind, variant, &cast)
                    .unwrap_or_else(|| panic!("{kind:?} variante {variant} no se pudo relatar"));
                assert!(!text.contains('{'), "{kind:?}: {text}");
                assert_eq!(
                    Some(text.as_str()),
                    extended_phrase(kind, variant, &cast).as_deref()
                );
                texts.push(text);
            }
            texts.sort();
            texts.dedup();
            assert_eq!(
                texts.len(),
                extended_variants(kind).len(),
                "{kind:?} repite variantes"
            );
        }
    }
}
