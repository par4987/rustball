//! Motor de relato con contexto de partido y torneo.
//!
//! [`Commentary`](crate::Commentary) relata los hechos puntuales (gol, remate,
//! falta...). Este módulo agrega la capa de *inteligencia* del relato: recibe un
//! [`NarrativeContext`] con el estado del partido (posesión, tiros, pases,
//! faltas, tarjetas, ritmo, estilos, torneo...) y decide qué comentar además de
//! esos hechos: tendencia de posesión, estilo de juego, calidad de los pases,
//! dureza, aburrimiento, momentum y evolución del torneo.
//!
//! El flujo típico desde la app:
//!
//! 1. Armar un [`NarrativeContext`] por frame con los datos del partido.
//! 2. [`NarrativeEngine::observe`] devuelve las líneas que corresponde contar
//!    (puede ser vacío).
//! 3. Mostrarlas en el HUD, o encolarlas con
//!    [`AudioEngine::observe_narrative`](crate::AudioEngine::observe_narrative).
//!
//! La selección es determinista: el mismo contexto y la misma semilla producen
//! exactamente las mismas líneas. Cada categoría tiene umbrales, prioridad y
//! enfriamiento (cooldown), y el motor evita repetir frases recientes.

use std::collections::VecDeque;

use crate::commentary::{phrase, CommentaryLine};
use crate::lines::{self, ContextKey};
use crate::numbers::{
    counted, number_to_words, ordinal_to_words, percent_number_to_words, percent_rounded,
};
use crate::stadium::{Scoreline, Side, StadiumEvent};

/// Semilla por defecto del RNG determinista del relato.
pub const NARRATIVE_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// Cantidad máxima de líneas que devuelve una observación (configurable).
pub const NARRATIVE_MAX_LINES: usize = 2;

/// Cantidad de textos recientes que el motor recuerda para no repetirlos.
pub const NARRATIVE_HISTORY: usize = 6;

/// Diferencia de posesión (en fracción) que se considera cambio de momentum.
pub const POSSESSION_SWING: f32 = 0.10;

/// Posesión a partir de la cual un equipo domina el partido.
pub const POSSESSION_DOMINANCE: f32 = 0.62;

/// Minuto a partir del cual se comenta la posesión (antes es ruido).
pub const POSSESSION_MIN_MINUTE: u32 = 10;

/// Faltas totales a partir de las cuales el partido es "brusco".
pub const ROUGH_FOULS: u32 = 12;

/// Tarjetas totales a partir de las cuales el partido es "brusco".
pub const ROUGH_CARDS: u32 = 4;

/// Faltas por minuto a partir de las cuales el partido es "brusco".
pub const ROUGH_FOULS_PER_MINUTE: f32 = 0.35;

/// Ritmo (ataques por minuto) por debajo del cual el partido aburre.
pub const LOW_TEMPO: f32 = 0.5;

/// Minuto a partir del cual se puede hablar de aburrimiento.
pub const BOREDOM_MIN_MINUTE: u32 = 15;

/// Remates totales máximos para considerar el partido sin ocasiones.
pub const BOREDOM_MAX_SHOTS: u32 = 2;

/// Intentos de pase totales mínimos para juzgar la precisión.
pub const PASS_MIN_ATTEMPTS: u32 = 40;

/// Intentos de pase mínimos por equipo para juzgar su precisión.
///
/// Con pocos intentos la precisión es anecdótica (dos de dos es "cien por
/// ciento"): mejor no decir el número que decir uno engañoso.
pub const PASS_MIN_ATTEMPTS_PER_SIDE: u32 = 20;

/// Precisión de pases por debajo de la cual se critica.
pub const PASS_ACCURACY_LOW: f32 = 0.70;

/// Precisión de pases por encima de la cual se elogia.
pub const PASS_ACCURACY_HIGH: f32 = 0.88;

/// Minuto a partir del cual se comenta el estilo de juego.
pub const STYLE_MIN_MINUTE: u32 = 8;

/// Demora del relato de contexto respecto del reloj del partido.
const NARRATIVE_DELAY: f32 = 0.15;

/// Separación entre líneas devueltas por una misma observación.
const NARRATIVE_GAP: f32 = 0.3;

/// Categoría del relato.
///
/// [`NarrativeCategory::Event`] es un hecho puntual (gol, falta...); el resto
/// son comentarios de contexto que el motor elige según los umbrales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NarrativeCategory {
    /// Hecho puntual del partido (gol, remate, tarjeta...).
    Event,
    /// Evolución en el torneo: ronda, tabla, racha, últimos resultados.
    Tournament,
    /// Cambio de inercia: la posesión se dio vuelta.
    Momentum,
    /// Dureza del partido: faltas y tarjetas.
    Roughness,
    /// Tendencia de posesión de un equipo.
    Possession,
    /// Calidad de los pases.
    Passing,
    /// Estilo de juego de un equipo.
    Style,
    /// Partido trabado, sin ritmo ni ocasiones.
    Boredom,
}

impl NarrativeCategory {
    /// Cantidad de categorías.
    pub const COUNT: usize = 8;

    /// Todas las categorías.
    pub const ALL: [NarrativeCategory; NarrativeCategory::COUNT] = [
        NarrativeCategory::Event,
        NarrativeCategory::Tournament,
        NarrativeCategory::Momentum,
        NarrativeCategory::Roughness,
        NarrativeCategory::Possession,
        NarrativeCategory::Passing,
        NarrativeCategory::Style,
        NarrativeCategory::Boredom,
    ];

    /// Índice estable de la categoría (para arrays de cooldowns).
    pub fn index(self) -> usize {
        match self {
            NarrativeCategory::Event => 0,
            NarrativeCategory::Tournament => 1,
            NarrativeCategory::Momentum => 2,
            NarrativeCategory::Roughness => 3,
            NarrativeCategory::Possession => 4,
            NarrativeCategory::Passing => 5,
            NarrativeCategory::Style => 6,
            NarrativeCategory::Boredom => 7,
        }
    }

    /// Prioridad de selección: más alta se elige antes.
    ///
    /// Los hechos puntuales ganan siempre; entre las categorías de contexto, el
    /// torneo y el momentum valen más que la tendencia de fondo.
    pub fn priority(self) -> u8 {
        match self {
            NarrativeCategory::Event => 100,
            NarrativeCategory::Tournament => 90,
            NarrativeCategory::Momentum => 70,
            NarrativeCategory::Roughness => 60,
            NarrativeCategory::Possession => 55,
            NarrativeCategory::Passing => 50,
            NarrativeCategory::Style => 40,
            NarrativeCategory::Boredom => 30,
        }
    }

    /// Enfriamiento en segundos de partido tras relatar esta categoría.
    ///
    /// Evita que el relato se repita: una misma categoría no vuelve a sonar
    /// hasta que pasa este tiempo (los hechos puntuales no tienen cooldown).
    pub fn cooldown(self) -> f32 {
        match self {
            NarrativeCategory::Event => 0.0,
            // Cooldowns cortos: el relato acompaña el partido sin callarse
            // demasiado tiempo entre observaciones.
            NarrativeCategory::Tournament => 180.0,
            NarrativeCategory::Momentum => 60.0,
            NarrativeCategory::Roughness => 75.0,
            NarrativeCategory::Possession => 70.0,
            NarrativeCategory::Passing => 80.0,
            NarrativeCategory::Style => 180.0,
            NarrativeCategory::Boredom => 90.0,
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            NarrativeCategory::Event => "Hecho",
            NarrativeCategory::Tournament => "Torneo",
            NarrativeCategory::Momentum => "Momentum",
            NarrativeCategory::Roughness => "Dureza",
            NarrativeCategory::Possession => "Posesión",
            NarrativeCategory::Passing => "Pases",
            NarrativeCategory::Style => "Estilo",
            NarrativeCategory::Boredom => "Aburrimiento",
        }
    }
}

/// Estilo de juego de un equipo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TeamStyle {
    /// Presión alta y recuperación arriba.
    Presion,
    /// Posesión y circulación paciente.
    #[default]
    Posesion,
    /// Juego directo: pelotazo y pelea de la segunda pelota.
    Pelotazo,
    /// Repliegue y contraataque.
    Contraataque,
}

impl TeamStyle {
    /// Cantidad de estilos.
    pub const COUNT: usize = 4;

    /// Todos los estilos.
    pub const ALL: [TeamStyle; TeamStyle::COUNT] = [
        TeamStyle::Presion,
        TeamStyle::Posesion,
        TeamStyle::Pelotazo,
        TeamStyle::Contraataque,
    ];

    /// Índice estable del estilo.
    pub fn index(self) -> usize {
        match self {
            TeamStyle::Presion => 0,
            TeamStyle::Posesion => 1,
            TeamStyle::Pelotazo => 2,
            TeamStyle::Contraataque => 3,
        }
    }

    /// Texto para UI y logs.
    pub fn label(self) -> &'static str {
        match self {
            TeamStyle::Presion => "Presión",
            TeamStyle::Posesion => "Posesión",
            TeamStyle::Pelotazo => "Pelotazo",
            TeamStyle::Contraataque => "Contraataque",
        }
    }
}

/// Resultado de un partido anterior, desde el punto de vista de un equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatchOutcome {
    /// Victoria.
    Win,
    /// Empate.
    Draw,
    /// Derrota.
    Loss,
}

impl MatchOutcome {
    /// Cantidad de resultados.
    pub const COUNT: usize = 3;

    /// Todos los resultados.
    pub const ALL: [MatchOutcome; MatchOutcome::COUNT] =
        [MatchOutcome::Win, MatchOutcome::Draw, MatchOutcome::Loss];

    /// Resultado a partir de los goles a favor y en contra.
    pub fn from_goals(goals_for: u8, goals_against: u8) -> Self {
        match goals_for.cmp(&goals_against) {
            std::cmp::Ordering::Greater => MatchOutcome::Win,
            std::cmp::Ordering::Equal => MatchOutcome::Draw,
            std::cmp::Ordering::Less => MatchOutcome::Loss,
        }
    }

    /// Etiqueta corta (`G` / `E` / `P`).
    pub fn label(self) -> &'static str {
        match self {
            MatchOutcome::Win => "G",
            MatchOutcome::Draw => "E",
            MatchOutcome::Loss => "P",
        }
    }
}

/// Datos de un equipo para el relato: nombre, estilo y su situación en el torneo.
#[derive(Debug, Clone, PartialEq)]
pub struct TeamNarrative {
    /// Nombre del equipo tal como aparece en las frases.
    pub name: String,
    /// Estilo de juego.
    pub style: TeamStyle,
    /// Puesto en la tabla del torneo (si se juega un torneo).
    pub position: Option<u8>,
    /// Puntos en el torneo.
    pub points: Option<u16>,
    /// Últimos resultados, del más viejo al más reciente.
    pub recent_results: Vec<MatchOutcome>,
    /// Racha: `> 0` victorias seguidas, `< 0` derrotas seguidas, `0` sin racha.
    pub streak: i8,
}

impl TeamNarrative {
    /// Equipo con el estilo por defecto (posesión) y sin datos de torneo.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            style: TeamStyle::default(),
            position: None,
            points: None,
            recent_results: Vec::new(),
            streak: 0,
        }
    }

    /// Cambia el estilo de juego.
    pub fn with_style(mut self, style: TeamStyle) -> Self {
        self.style = style;
        self
    }

    /// Carga el puesto en la tabla.
    pub fn with_position(mut self, position: u8) -> Self {
        self.position = Some(position);
        self
    }

    /// Carga los puntos del torneo.
    pub fn with_points(mut self, points: u16) -> Self {
        self.points = Some(points);
        self
    }

    /// Carga los últimos resultados (del más viejo al más reciente).
    pub fn with_recent_results(mut self, results: impl IntoIterator<Item = MatchOutcome>) -> Self {
        self.recent_results = results.into_iter().collect();
        self
    }

    /// Carga la racha (positiva: victorias; negativa: derrotas).
    pub fn with_streak(mut self, streak: i8) -> Self {
        self.streak = streak;
        self
    }

    /// ¿Hay algún dato de torneo para contar?
    pub fn has_form(&self) -> bool {
        self.position.is_some()
            || self.points.is_some()
            || !self.recent_results.is_empty()
            || self.streak != 0
    }

    /// Últimos resultados en formato corto (`G E P G`).
    pub fn form_label(&self) -> String {
        self.recent_results
            .iter()
            .map(|result| result.label())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Contexto del torneo en el que se juega el partido.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TournamentNarrative {
    /// Ronda o fecha actual ("Semifinal", "Fecha 7").
    pub round: String,
    /// Nombre del torneo ("Copa de Invierno").
    pub name: String,
}

impl TournamentNarrative {
    /// Torneo en la ronda indicada.
    pub fn new(round: impl Into<String>) -> Self {
        Self {
            round: round.into(),
            name: String::new(),
        }
    }

    /// Agrega el nombre del torneo.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }
}

/// Foto del partido que la app entrega al relato.
///
/// Los arrays de estadísticas usan el orden de [`Side`]: índice 0 el local y
/// índice 1 el visitante. Todos los campos son públicos para que la app los
/// complete a medida; los métodos `with_*` cubren los casos más comunes.
#[derive(Debug, Clone, PartialEq)]
pub struct NarrativeContext {
    /// Reloj del partido en segundos.
    pub clock: f32,
    /// Marcador actual.
    pub scoreline: Scoreline,
    /// Datos del equipo local.
    pub home: TeamNarrative,
    /// Datos del equipo visitante.
    pub away: TeamNarrative,
    /// Posesión cruda por equipo (se normaliza al leerla).
    pub possession: [f32; 2],
    /// Tiros por equipo.
    pub shots: [u32; 2],
    /// Tiros al arco por equipo.
    pub shots_on_target: [u32; 2],
    /// Pases intentados por equipo.
    pub passes_attempted: [u32; 2],
    /// Pases completados por equipo.
    pub passes_completed: [u32; 2],
    /// Faltas por equipo.
    pub fouls: [u32; 2],
    /// Tarjetas amarillas por equipo.
    pub yellow_cards: [u32; 2],
    /// Tarjetas rojas por equipo.
    pub red_cards: [u32; 2],
    /// Ritmo: ataques por minuto.
    pub attacks_per_minute: f32,
    /// Eventos nuevos desde la última observación (la app los acumula y los
    /// limpia después de observar).
    pub events: Vec<StadiumEvent>,
    /// Datos del torneo, si el partido es de torneo.
    pub tournament: Option<TournamentNarrative>,
}

impl NarrativeContext {
    /// Contexto de un partido entre dos equipos, sin estadísticas cargadas.
    pub fn new(home: impl Into<String>, away: impl Into<String>) -> Self {
        Self {
            clock: 0.0,
            scoreline: Scoreline::DRAW,
            home: TeamNarrative::new(home),
            away: TeamNarrative::new(away),
            possession: [0.5, 0.5],
            shots: [0; 2],
            shots_on_target: [0; 2],
            passes_attempted: [0; 2],
            passes_completed: [0; 2],
            fouls: [0; 2],
            yellow_cards: [0; 2],
            red_cards: [0; 2],
            attacks_per_minute: 1.0,
            events: Vec::new(),
            tournament: None,
        }
    }

    /// Minuto del partido.
    pub fn minute(&self) -> u32 {
        (self.clock.max(0.0) / 60.0) as u32
    }

    /// Datos del equipo del lado indicado.
    pub fn team(&self, side: Side) -> &TeamNarrative {
        match side {
            Side::Home => &self.home,
            Side::Away => &self.away,
        }
    }

    /// Nombre del equipo del lado indicado.
    pub fn team_name(&self, side: Side) -> &str {
        &self.team(side).name
    }

    /// Posesión normalizada del lado indicado, en `[0, 1]`.
    pub fn possession_share(&self, side: Side) -> f32 {
        // Una posesión no finita (NaN) no puede romper el relato: cuenta cero.
        let home = sanitize_stat(self.possession[0]);
        let away = sanitize_stat(self.possession[1]);
        let total = home + away;
        if !total.is_finite() || total <= f32::EPSILON {
            0.5
        } else {
            match side {
                Side::Home => home / total,
                Side::Away => away / total,
            }
        }
    }

    /// Porcentajes enteros de posesión de los dos equipos.
    ///
    /// Se redondea el local y el visitante recibe el complemento: los dos
    /// suman siempre 100 y ninguno llega a 100 (un 100/100 sería imposible y un
    /// 100 absoluto no es creíble con datos en vivo).
    pub fn possession_percent_pair(&self) -> (u32, u32) {
        let home = (self.possession_share(Side::Home) * 100.0)
            .round()
            .clamp(0.0, 100.0) as i32;
        let mut home = home;
        let mut away = 100 - home;
        if home == 100 {
            home = 99;
            away = 1;
        }
        if away == 100 {
            away = 99;
            home = 1;
        }
        (home as u32, away as u32)
    }

    /// Porcentaje entero de posesión del lado indicado (complementario).
    pub fn possession_percent(&self, side: Side) -> u32 {
        let (home, away) = self.possession_percent_pair();
        match side {
            Side::Home => home,
            Side::Away => away,
        }
    }

    /// Precisión de pases del lado indicado, si el dato es confiable.
    ///
    /// Es `completados / intentados`. Devuelve `None` sin intentos o si los
    /// completados superan a los intentos: ese dato está roto y no se puede
    /// convertir en un porcentaje honesto.
    pub fn pass_accuracy(&self, side: Side) -> Option<f32> {
        let attempted = self.passes_attempted[side.index()];
        let completed = self.passes_completed[side.index()];
        if attempted == 0 || completed > attempted {
            return None;
        }
        Some(completed as f32 / attempted as f32)
    }

    /// Porcentaje entero de precisión de pases, si se puede afirmar.
    ///
    /// Usa el mismo redondeo que el resumen del partido (`{:.0}`), así que el
    /// número que dice el relato es el que muestra el resumen. Devuelve `None`
    /// con muestra insuficiente, con datos inconsistentes o cuando el
    /// porcentaje redondea a 100: no se anuncia una precisión perfecta.
    pub fn pass_accuracy_percent(&self, side: Side) -> Option<u32> {
        if self.passes_attempted[side.index()] < PASS_MIN_ATTEMPTS_PER_SIDE {
            return None;
        }
        let accuracy = self.pass_accuracy(side)?;
        let percent = percent_rounded(accuracy);
        (percent < 100).then_some(percent)
    }

    /// Precisión de tiro del lado indicado (tiros al arco / tiros), si tiró.
    pub fn shot_accuracy(&self, side: Side) -> Option<f32> {
        let shots = self.shots[side.index()];
        if shots == 0 {
            return None;
        }
        let on_target = self.shots_on_target[side.index()].min(shots);
        Some(on_target as f32 / shots as f32)
    }

    /// Tiros totales de los dos equipos.
    pub fn total_shots(&self) -> u32 {
        self.shots[0] + self.shots[1]
    }

    /// Faltas totales de los dos equipos.
    pub fn total_fouls(&self) -> u32 {
        self.fouls[0] + self.fouls[1]
    }

    /// Tarjetas totales (amarillas y rojas) de los dos equipos.
    pub fn total_cards(&self) -> u32 {
        self.yellow_cards[0] + self.yellow_cards[1] + self.red_cards[0] + self.red_cards[1]
    }

    /// Faltas por minuto jugado (con un piso de un minuto para el arranque).
    pub fn fouls_per_minute(&self) -> f32 {
        let minutes = (self.clock / 60.0).max(1.0);
        self.total_fouls() as f32 / minutes
    }

    /// Carga el reloj del partido.
    pub fn with_clock(mut self, clock: f32) -> Self {
        self.clock = clock;
        self
    }

    /// Carga el marcador.
    pub fn with_scoreline(mut self, scoreline: Scoreline) -> Self {
        self.scoreline = scoreline;
        self
    }

    /// Carga la posesión de cada equipo (se normaliza al leerla).
    pub fn with_possession(mut self, home: f32, away: f32) -> Self {
        self.possession = [home, away];
        self
    }

    /// Carga los tiros de cada equipo.
    pub fn with_shots(mut self, home: u32, away: u32) -> Self {
        self.shots = [home, away];
        self
    }

    /// Carga los tiros al arco de cada equipo.
    pub fn with_shots_on_target(mut self, home: u32, away: u32) -> Self {
        self.shots_on_target = [home, away];
        self
    }

    /// Carga pases intentados y completados por equipo.
    pub fn with_passes(mut self, attempted: [u32; 2], completed: [u32; 2]) -> Self {
        self.passes_attempted = attempted;
        self.passes_completed = completed;
        self
    }

    /// Carga las faltas de cada equipo.
    pub fn with_fouls(mut self, home: u32, away: u32) -> Self {
        self.fouls = [home, away];
        self
    }

    /// Carga las tarjetas (amarillas y rojas) de cada equipo.
    pub fn with_cards(mut self, yellow: [u32; 2], red: [u32; 2]) -> Self {
        self.yellow_cards = yellow;
        self.red_cards = red;
        self
    }

    /// Carga el ritmo (ataques por minuto).
    pub fn with_tempo(mut self, attacks_per_minute: f32) -> Self {
        self.attacks_per_minute = attacks_per_minute;
        self
    }

    /// Carga los eventos nuevos que el relato debe contar.
    pub fn with_events(mut self, events: impl IntoIterator<Item = StadiumEvent>) -> Self {
        self.events = events.into_iter().collect();
        self
    }

    /// Carga los datos del torneo.
    pub fn with_tournament(mut self, tournament: TournamentNarrative) -> Self {
        self.tournament = Some(tournament);
        self
    }

    /// Reemplaza los datos del equipo local.
    pub fn with_home_team(mut self, team: TeamNarrative) -> Self {
        self.home = team;
        self
    }

    /// Reemplaza los datos del equipo visitante.
    pub fn with_away_team(mut self, team: TeamNarrative) -> Self {
        self.away = team;
        self
    }
}

impl Default for NarrativeContext {
    fn default() -> Self {
        Self::new("Local", "Visitante")
    }
}

/// RNG determinista y mínimo (xorshift64*), sin dependencias externas.
#[derive(Debug, Clone)]
struct NarrativeRng {
    state: u64,
}

impl NarrativeRng {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { NARRATIVE_SEED } else { seed },
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, upper: usize) -> usize {
        debug_assert!(upper > 0);
        (self.next_u64() % upper as u64) as usize
    }
}

/// Candidato de relato generado antes de la selección.
#[derive(Debug, Clone)]
struct Candidate {
    category: NarrativeCategory,
    text: String,
    event: Option<StadiumEvent>,
}

impl Candidate {
    fn context(category: NarrativeCategory, text: String) -> Self {
        Self {
            category,
            text,
            event: None,
        }
    }
}

/// Motor de relato con contexto.
///
/// Mantiene el RNG, los cooldowns por categoría y la memoria de frases
/// recientes. Es determinista: dos motores con la misma semilla que observan la
/// misma secuencia de contextos producen las mismas líneas.
#[derive(Debug, Clone)]
pub struct NarrativeEngine {
    seed: u64,
    rng: NarrativeRng,
    cooldowns: [f32; NarrativeCategory::COUNT],
    last_category: Option<NarrativeCategory>,
    last_text: Option<String>,
    recent_texts: VecDeque<String>,
    prev_possession: Option<f32>,
    last_clock: f32,
    enabled: bool,
    max_lines: usize,
    event_counter: u64,
    observations: u64,
}

impl NarrativeEngine {
    /// Motor con la semilla por defecto.
    pub fn new() -> Self {
        Self::with_seed(NARRATIVE_SEED)
    }

    /// Motor con una semilla explícita (misma semilla = mismo relato).
    pub fn with_seed(seed: u64) -> Self {
        Self {
            seed,
            rng: NarrativeRng::new(seed),
            cooldowns: [0.0; NarrativeCategory::COUNT],
            last_category: None,
            last_text: None,
            recent_texts: VecDeque::new(),
            prev_possession: None,
            last_clock: 0.0,
            enabled: true,
            max_lines: NARRATIVE_MAX_LINES,
            event_counter: 0,
            observations: 0,
        }
    }

    /// Prende o apaga el relato de contexto.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// ¿El relato está prendido?
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Máximo de líneas devueltas por observación (mínimo 1).
    pub fn set_max_lines(&mut self, max_lines: usize) {
        self.max_lines = max_lines.max(1);
    }

    /// Máximo de líneas devueltas por observación.
    pub fn max_lines(&self) -> usize {
        self.max_lines
    }

    /// Última categoría relatada, si hubo alguna.
    pub fn last_category(&self) -> Option<NarrativeCategory> {
        self.last_category
    }

    /// Enfriamiento restante de una categoría, en segundos de partido.
    pub fn cooldown_remaining(&self, category: NarrativeCategory) -> f32 {
        self.cooldowns[category.index()]
    }

    /// Observaciones hechas hasta ahora.
    pub fn observations(&self) -> u64 {
        self.observations
    }

    /// Vuelve el motor a cero (mismo RNG de arranque).
    pub fn reset(&mut self) {
        self.rng = NarrativeRng::new(self.seed);
        self.cooldowns = [0.0; NarrativeCategory::COUNT];
        self.last_category = None;
        self.last_text = None;
        self.recent_texts.clear();
        self.prev_possession = None;
        self.last_clock = 0.0;
        self.event_counter = 0;
        self.observations = 0;
    }

    /// Observa el contexto del partido y devuelve las líneas que corresponde
    /// relatar ahora (puede ser vacío).
    ///
    /// Los eventos del contexto se relatan siempre (son hechos); el resto de
    /// las categorías se eligen por prioridad, respetando sus umbrales, sus
    /// cooldowns y la memoria de frases recientes.
    pub fn observe(&mut self, context: &NarrativeContext) -> Vec<CommentaryLine> {
        if !self.enabled {
            return Vec::new();
        }
        let clock = context.clock.max(0.0);
        if clock < self.last_clock {
            // El reloj volvió atrás: arrancó otro partido, volvemos a cero.
            self.reset();
        }
        let dt = (clock - self.last_clock).max(0.0);
        self.last_clock = clock;
        for cooldown in &mut self.cooldowns {
            *cooldown = (*cooldown - dt).max(0.0);
        }

        let possession_home = context.possession_share(Side::Home);
        let swing = self
            .prev_possession
            .map(|previous| possession_home - previous);
        self.prev_possession = Some(possession_home);

        let mut candidates: Vec<Candidate> = Vec::new();

        // Hechos puntuales: siempre se relatan (rotando variantes).
        for event in &context.events {
            let variant =
                (self.event_counter as usize) % lines::event_variants(*event).len().max(1);
            self.event_counter = self.event_counter.wrapping_add(1);
            candidates.push(Candidate {
                category: NarrativeCategory::Event,
                text: phrase(
                    *event,
                    variant,
                    &context.home.name,
                    &context.away.name,
                    context.scoreline,
                ),
                event: Some(*event),
            });
        }

        if self.ready(NarrativeCategory::Tournament) {
            if let Some(text) = self.tournament_line(context) {
                candidates.push(Candidate::context(NarrativeCategory::Tournament, text));
            }
        }
        if self.ready(NarrativeCategory::Momentum) {
            if let Some(text) = self.momentum_line(context, swing) {
                candidates.push(Candidate::context(NarrativeCategory::Momentum, text));
            }
        }
        if self.ready(NarrativeCategory::Roughness) {
            if let Some(text) = self.roughness_line(context) {
                candidates.push(Candidate::context(NarrativeCategory::Roughness, text));
            }
        }
        if self.ready(NarrativeCategory::Possession) {
            if let Some(text) = self.possession_line(context) {
                candidates.push(Candidate::context(NarrativeCategory::Possession, text));
            }
        }
        if self.ready(NarrativeCategory::Passing) {
            if let Some(text) = self.passing_line(context) {
                candidates.push(Candidate::context(NarrativeCategory::Passing, text));
            }
        }
        if self.ready(NarrativeCategory::Style) {
            if let Some(text) = self.style_line(context) {
                candidates.push(Candidate::context(NarrativeCategory::Style, text));
            }
        }
        if self.ready(NarrativeCategory::Boredom) {
            if let Some(text) = self.boredom_line(context) {
                candidates.push(Candidate::context(NarrativeCategory::Boredom, text));
            }
        }

        // Prioridad: eventos > contexto. El sort es estable, así que dentro de
        // una misma prioridad se conserva el orden de generación.
        candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.category.priority()));

        let mut lines: Vec<CommentaryLine> = Vec::new();
        for candidate in candidates {
            if lines.len() >= self.max_lines {
                break;
            }
            if candidate.category != NarrativeCategory::Event {
                if self.cooldowns[candidate.category.index()] > 0.0 {
                    continue;
                }
                if self.last_text.as_deref() == Some(candidate.text.as_str()) {
                    continue;
                }
                if self.recent_texts.iter().any(|text| text == &candidate.text) {
                    continue;
                }
            }
            let at = clock + NARRATIVE_DELAY + NARRATIVE_GAP * lines.len() as f32;
            lines.push(CommentaryLine {
                at,
                origin: clock,
                event: candidate.event,
                scoreline: context.scoreline,
                text: candidate.text.clone(),
                category: candidate.category,
            });
            if candidate.category != NarrativeCategory::Event {
                self.cooldowns[candidate.category.index()] = candidate.category.cooldown();
            }
            self.last_category = Some(candidate.category);
            self.last_text = Some(candidate.text.clone());
            self.recent_texts.push_back(candidate.text);
            while self.recent_texts.len() > NARRATIVE_HISTORY {
                self.recent_texts.pop_front();
            }
        }
        self.observations = self.observations.wrapping_add(1);
        lines
    }

    fn ready(&self, category: NarrativeCategory) -> bool {
        self.cooldowns[category.index()] <= 0.0
    }

    /// Elige una variante que no se haya dicho hace poco.
    fn pick_text(&mut self, variants: &[String]) -> Option<String> {
        if variants.is_empty() {
            return None;
        }
        let start = self.rng.below(variants.len());
        for offset in 0..variants.len() {
            let text = &variants[(start + offset) % variants.len()];
            if self.last_text.as_deref() != Some(text.as_str())
                && !self.recent_texts.iter().any(|recent| recent == text)
            {
                return Some(text.clone());
            }
        }
        None
    }

    fn tournament_line(&mut self, context: &NarrativeContext) -> Option<String> {
        let tournament = context.tournament.as_ref()?;
        let round = tournament.round.trim();
        let home_has = context.home.has_form();
        let away_has = context.away.has_form();
        if !home_has && !away_has {
            if round.is_empty() {
                return None;
            }
            return self.pick_text(&context_texts(
                ContextKey::TournamentRound,
                &[("round", round)],
            ));
        }
        let side = match (home_has, away_has) {
            (true, true) => Side::ALL[self.rng.below(Side::ALL.len())],
            (true, false) => Side::Home,
            (false, true) => Side::Away,
            (false, false) => unreachable!("ya se resolvió arriba"),
        };
        let team = context.team(side);
        let name = team.name.as_str();
        let round_prefix = if round.is_empty() {
            String::new()
        } else {
            format!("En {round}, ")
        };
        let mut variants: Vec<String> = Vec::new();
        if let Some(table_clause) = table_clause(team) {
            variants.extend(context_texts(
                ContextKey::TournamentTable,
                &[
                    ("round_prefix", &round_prefix),
                    ("name", name),
                    ("table_clause", &table_clause),
                ],
            ));
        }
        if !team.recent_results.is_empty() {
            let form = form_words(&team.recent_results);
            variants.extend(context_texts(
                ContextKey::TournamentForm,
                &[
                    ("round_prefix", &round_prefix),
                    ("name", name),
                    ("form", &form),
                ],
            ));
        }
        if team.streak != 0 {
            let streak_clause = streak_clause(team.streak);
            variants.extend(context_texts(
                ContextKey::TournamentStreak,
                &[
                    ("round_prefix", &round_prefix),
                    ("name", name),
                    ("streak_clause", &streak_clause),
                ],
            ));
        }
        self.pick_text(&variants)
    }

    fn momentum_line(&mut self, context: &NarrativeContext, swing: Option<f32>) -> Option<String> {
        let swing = swing?;
        if swing.abs() < POSSESSION_SWING {
            return None;
        }
        let side = if swing > 0.0 { Side::Home } else { Side::Away };
        let name = context.team(side).name.as_str();
        let other = context.team(side.other()).name.as_str();
        let share = percent_number_to_words(context.possession_percent(side));
        let variants = context_texts(
            ContextKey::Momentum,
            &[("name", name), ("rival", other), ("pct", &share)],
        );
        self.pick_text(&variants)
    }

    fn roughness_line(&mut self, context: &NarrativeContext) -> Option<String> {
        let fouls = context.total_fouls();
        let cards = context.total_cards();
        let per_minute = context.fouls_per_minute();
        let rough = fouls >= ROUGH_FOULS
            || cards >= ROUGH_CARDS
            || (context.minute() >= 10 && per_minute >= ROUGH_FOULS_PER_MINUTE);
        if !rough {
            return None;
        }
        let home = &context.home.name;
        let away = &context.away.name;
        let fouls_words = counted(fouls, "una falta", "faltas");
        let home_fouls = counted(context.fouls[Side::Home.index()], "una falta", "faltas");
        let away_fouls = counted(context.fouls[Side::Away.index()], "una falta", "faltas");
        let cards_clause = counted(cards, "una tarjeta", "tarjetas");
        let minute = number_to_words(context.minute());
        let variants = context_texts(
            ContextKey::Roughness,
            &[
                ("home", home),
                ("away", away),
                ("fouls", &fouls_words),
                ("cards", &cards_clause),
                ("home_fouls", &home_fouls),
                ("away_fouls", &away_fouls),
                ("minute", &minute),
            ],
        );
        self.pick_text(&variants)
    }

    fn passing_line(&mut self, context: &NarrativeContext) -> Option<String> {
        let attempted = context.passes_attempted[0] + context.passes_attempted[1];
        if attempted < PASS_MIN_ATTEMPTS {
            return None;
        }
        // Solo se habla de pases con dato confiable de los dos equipos: la
        // frase es del partido, no de un equipo suelto.
        let mut reliable: Vec<(Side, f32, u32)> = Vec::new();
        for side in Side::ALL {
            let Some(accuracy) = context.pass_accuracy(side) else {
                continue;
            };
            let Some(pct) = context.pass_accuracy_percent(side) else {
                continue;
            };
            reliable.push((side, accuracy, pct));
        }
        if reliable.is_empty() {
            // Sin porcentaje respaldado no se dice cifra: mejor no hablar de
            // pases que afirmar un número que el resumen no muestra igual.
            return None;
        }
        // El equipo con peor precisión es el que recibe la crítica.
        let (worst_side, worst_accuracy, worst_pct) =
            *reliable.iter().min_by(|a, b| a.1.total_cmp(&b.1))?;
        if worst_accuracy < PASS_ACCURACY_LOW {
            let name = &context.team(worst_side).name;
            let completed = context.passes_completed[worst_side.index()];
            let tries = context.passes_attempted[worst_side.index()];
            let pct = percent_number_to_words(worst_pct);
            let completed_words = counted(completed, "un pase", "pases");
            let attempt_words = counted(tries, "un intento", "intentos");
            let variants = context_texts(
                ContextKey::PassingLow,
                &[
                    ("name", name),
                    ("pct", &pct),
                    ("completed", &completed_words),
                    ("attempts", &attempt_words),
                ],
            );
            return self.pick_text(&variants);
        }
        if reliable.len() == 2
            && reliable
                .iter()
                .all(|(_, accuracy, _)| *accuracy >= PASS_ACCURACY_HIGH)
        {
            // Se elogia a un solo equipo: dos porcentajes en la misma frase se
            // pisan (y dos "cien por ciento" son imposibles).
            let (best_side, _, best_pct) = *reliable
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)))?;
            let name = &context.team(best_side).name;
            let pct = percent_number_to_words(best_pct);
            let variants = context_texts(ContextKey::PassingHigh, &[("name", name), ("pct", &pct)]);
            return self.pick_text(&variants);
        }
        None
    }

    fn possession_line(&mut self, context: &NarrativeContext) -> Option<String> {
        if context.minute() < POSSESSION_MIN_MINUTE {
            return None;
        }
        let home = context.possession_share(Side::Home);
        let side = if home >= 0.5 { Side::Home } else { Side::Away };
        let share = context.possession_share(side);
        if share < POSSESSION_DOMINANCE {
            return None;
        }
        let name = &context.team(side).name;
        let pct = percent_number_to_words(context.possession_percent(side));
        // El pool de posesión nombra solo al que domina: nunca mete dos
        // porcentajes en la misma frase (sería imposible que sumen bien).
        let variants = context_texts(ContextKey::Possession, &[("name", name), ("pct", &pct)]);
        self.pick_text(&variants)
    }

    fn style_line(&mut self, context: &NarrativeContext) -> Option<String> {
        if context.minute() < STYLE_MIN_MINUTE {
            return None;
        }
        let sides: Vec<Side> = Side::ALL
            .into_iter()
            .filter(|side| style_evidence(context, *side))
            .collect();
        if sides.is_empty() {
            return None;
        }
        let side = sides[self.rng.below(sides.len())];
        let name = context.team(side).name.as_str();
        let rival = context.team(side.other()).name.as_str();
        let key = match context.team(side).style {
            TeamStyle::Presion => ContextKey::StylePresion,
            TeamStyle::Posesion => ContextKey::StylePosesion,
            TeamStyle::Pelotazo => ContextKey::StylePelotazo,
            TeamStyle::Contraataque => ContextKey::StyleContraataque,
        };
        let variants = context_texts(key, &[("name", name), ("rival", rival)]);
        self.pick_text(&variants)
    }

    fn boredom_line(&mut self, context: &NarrativeContext) -> Option<String> {
        if context.minute() < BOREDOM_MIN_MINUTE {
            return None;
        }
        let shots = context.total_shots();
        let tempo = context.attacks_per_minute;
        if tempo >= LOW_TEMPO && shots > BOREDOM_MAX_SHOTS {
            return None;
        }
        let minute = context.minute();
        let shots_words = counted(shots, "un remate", "remates");
        let minute_words = number_to_words(minute);
        let variants = context_texts(
            ContextKey::Boredom,
            &[("shots", &shots_words), ("minute", &minute_words)],
        );
        self.pick_text(&variants)
    }
}

impl Default for NarrativeEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// ¿Las estadísticas respaldan el estilo declarado del equipo?
fn style_evidence(context: &NarrativeContext, side: Side) -> bool {
    let style = context.team(side).style;
    let share = context.possession_share(side);
    let other_accuracy = context.pass_accuracy(side.other());
    match style {
        TeamStyle::Presion => {
            context.fouls[side.index()] >= 5
                || other_accuracy.is_some_and(|accuracy| accuracy < 0.75)
        }
        TeamStyle::Posesion => share >= 0.58,
        TeamStyle::Pelotazo => context
            .pass_accuracy(side)
            .is_some_and(|accuracy| accuracy < 0.72),
        TeamStyle::Contraataque => share <= 0.42 && context.shots[side.index()] >= 3,
    }
}

/// Estadística cruda saneada: un valor no finito o negativo cuenta cero.
fn sanitize_stat(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// Textos de un pool de contexto con sus placeholders ya completados.
fn context_texts(key: ContextKey, fields: &[(&str, &str)]) -> Vec<String> {
    lines::context_variants(key)
        .iter()
        .map(|template| lines::render(template, fields))
        .collect()
}

/// Cláusula de tabla sin el nombre del equipo ("marcha tercero con diez puntos").
fn table_clause(team: &TeamNarrative) -> Option<String> {
    match (team.position, team.points) {
        (Some(position), Some(points)) => Some(format!(
            "marcha {} con {} puntos",
            ordinal_to_words(position as u32),
            number_to_words(points as u32)
        )),
        (Some(position), None) => Some(format!(
            "está {} en la tabla",
            ordinal_to_words(position as u32)
        )),
        (None, Some(points)) => Some(format!("suma {} puntos", number_to_words(points as u32))),
        (None, None) => None,
    }
}

/// Cláusula verbal de racha ("viene de tres victorias seguidas").
fn streak_clause(streak: i8) -> String {
    match streak {
        0 => String::new(),
        1 => "viene de una victoria seguida".to_string(),
        n if n > 1 => format!("viene de {} victorias seguidas", number_to_words(n as u32)),
        -1 => "carga con una derrota al hilo".to_string(),
        n => format!(
            "carga con {} derrotas al hilo",
            number_to_words(n.unsigned_abs() as u32)
        ),
    }
}

/// Últimos resultados en palabras con artículo ("una victoria, un empate y una
/// derrota").
fn form_words(results: &[MatchOutcome]) -> String {
    let words: Vec<&str> = results
        .iter()
        .map(|result| match result {
            MatchOutcome::Win => "una victoria",
            MatchOutcome::Draw => "un empate",
            MatchOutcome::Loss => "una derrota",
        })
        .collect();
    match words.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} y {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(clock: f32) -> NarrativeContext {
        NarrativeContext::new("Río Plate", "Boca del Sur")
            .with_clock(clock)
            .with_shots(5, 5)
    }

    fn categories(lines: &[CommentaryLine]) -> Vec<NarrativeCategory> {
        lines.iter().map(|line| line.category).collect()
    }

    #[test]
    fn category_catalog_is_complete() {
        assert_eq!(NarrativeCategory::ALL.len(), NarrativeCategory::COUNT);
        let mut priorities: Vec<u8> = NarrativeCategory::ALL
            .iter()
            .map(|category| category.priority())
            .collect();
        priorities.sort_unstable();
        priorities.dedup();
        assert_eq!(
            priorities.len(),
            NarrativeCategory::COUNT,
            "las prioridades deben ser distintas para que el orden sea estable"
        );
        for category in NarrativeCategory::ALL {
            assert_eq!(NarrativeCategory::ALL[category.index()], category);
            assert!(!category.label().is_empty());
            assert!(category.cooldown() >= 0.0);
        }
    }

    #[test]
    fn context_defaults_and_helpers() {
        let context = NarrativeContext::default();
        assert_eq!(context.home.name, "Local");
        assert_eq!(context.away.name, "Visitante");
        assert_eq!(context.minute(), 0);
        assert_eq!(context.possession_share(Side::Home), 0.5);
        assert_eq!(context.pass_accuracy(Side::Home), None);
        assert_eq!(context.total_fouls(), 0);
        assert_eq!(context.total_cards(), 0);
        // La posesión se normaliza aunque la app mande valores crudos.
        let context = context.with_possession(70.0, 30.0);
        assert!((context.possession_share(Side::Home) - 0.7).abs() < 1e-6);
        assert!((context.possession_share(Side::Away) - 0.3).abs() < 1e-6);
        let context = context.with_passes([10, 10], [8, 5]);
        assert_eq!(context.pass_accuracy(Side::Home), Some(0.8));
        assert_eq!(context.pass_accuracy(Side::Away), Some(0.5));
        let context = context.with_shots(5, 4).with_shots_on_target(1, 0);
        assert_eq!(context.shot_accuracy(Side::Home), Some(0.2));
        assert_eq!(context.shot_accuracy(Side::Away), Some(0.0));
    }

    #[test]
    fn match_outcome_from_goals() {
        assert_eq!(MatchOutcome::from_goals(2, 1), MatchOutcome::Win);
        assert_eq!(MatchOutcome::from_goals(1, 1), MatchOutcome::Draw);
        assert_eq!(MatchOutcome::from_goals(0, 3), MatchOutcome::Loss);
        assert_eq!(MatchOutcome::ALL.len(), MatchOutcome::COUNT);
        assert_eq!(TeamStyle::ALL.len(), TeamStyle::COUNT);
        let team = TeamNarrative::new("Río Plate")
            .with_recent_results([MatchOutcome::Win, MatchOutcome::Draw])
            .with_streak(2);
        assert_eq!(team.form_label(), "G E");
        assert!(team.has_form());
    }

    #[test]
    fn possession_dominance_triggers_possession_line() {
        let mut engine = NarrativeEngine::new();
        let lines = engine.observe(&context(1200.0).with_possession(0.68, 0.32));
        let line = lines
            .iter()
            .find(|line| line.category == NarrativeCategory::Possession)
            .expect("la posesión dominante debe comentarse");
        assert!(line.text.contains("Río Plate"), "{}", line.text);
        assert!(line.event.is_none());
    }

    #[test]
    fn possession_swing_triggers_momentum() {
        let mut engine = NarrativeEngine::new();
        engine.observe(&context(600.0).with_possession(0.5, 0.5));
        let lines = engine.observe(&context(660.0).with_possession(0.66, 0.34));
        assert!(
            categories(&lines).contains(&NarrativeCategory::Momentum),
            "{lines:?}"
        );
        assert_eq!(lines[0].category, NarrativeCategory::Momentum);
    }

    #[test]
    fn many_fouls_trigger_roughness() {
        let mut engine = NarrativeEngine::new();
        let lines = engine.observe(&context(1500.0).with_fouls(8, 8));
        assert!(
            categories(&lines).contains(&NarrativeCategory::Roughness),
            "{lines:?}"
        );
    }

    #[test]
    fn low_tempo_triggers_boredom() {
        let mut engine = NarrativeEngine::new();
        let lines = engine.observe(&context(1500.0).with_tempo(0.1).with_shots(0, 1));
        assert!(
            categories(&lines).contains(&NarrativeCategory::Boredom),
            "{lines:?}"
        );
    }

    #[test]
    fn poor_passing_triggers_passing_line() {
        let mut engine = NarrativeEngine::new();
        let lines = engine.observe(&context(1200.0).with_passes([60, 60], [30, 55]));
        let line = lines
            .iter()
            .find(|line| line.category == NarrativeCategory::Passing)
            .expect("la imprecisión debe comentarse");
        assert!(line.text.contains("Río Plate"), "{}", line.text);
    }

    #[test]
    fn pass_accuracy_percent_is_the_summary_number_and_never_perfect() {
        let context = NarrativeContext::new("Río Plate", "Boca del Sur");
        // Los números del pedido: 23/66 y 72/116.
        let requested = context.clone().with_passes([66, 116], [23, 72]);
        assert_eq!(requested.pass_accuracy_percent(Side::Home), Some(35));
        assert_eq!(requested.pass_accuracy_percent(Side::Away), Some(62));
        // Una precisión perfecta no se anuncia: se omite la cifra.
        let perfect = context.clone().with_passes([100, 100], [100, 99]);
        assert_eq!(perfect.pass_accuracy_percent(Side::Home), None);
        assert_eq!(perfect.pass_accuracy_percent(Side::Away), Some(99));
        // Dato inconsistente (más completados que intentos) o sin muestra.
        let broken = context.clone().with_passes([30, 30], [31, 5]);
        assert_eq!(broken.pass_accuracy_percent(Side::Home), None);
        let few = context.with_passes([10, 19], [5, 10]);
        assert_eq!(few.pass_accuracy_percent(Side::Home), None);
        assert_eq!(few.pass_accuracy_percent(Side::Away), None);
    }

    #[test]
    fn passing_line_names_the_worst_team_and_never_exaggerates() {
        let mut engine = NarrativeEngine::new();
        let lines = engine.observe(&context(1200.0).with_passes([60, 60], [45, 30]));
        let line = lines
            .iter()
            .find(|line| line.category == NarrativeCategory::Passing)
            .expect("la imprecisión debe comentarse");
        // El 50% del visitante es el peor dato: la frase es sobre él.
        assert!(line.text.contains("Boca del Sur"), "{}", line.text);
        assert!(!line.text.contains("cien por ciento"), "{}", line.text);
        assert!(
            !line.text.contains("noventa y nueve por ciento"),
            "{}",
            line.text
        );
    }

    #[test]
    fn perfect_passing_is_never_narrated_as_ninety_nine() {
        let mut engine = NarrativeEngine::new();
        let lines = engine.observe(&context(1200.0).with_passes([100, 100], [100, 100]));
        let passing: Vec<_> = lines
            .iter()
            .filter(|line| line.category == NarrativeCategory::Passing)
            .collect();
        assert!(passing.is_empty(), "{passing:?}");
    }

    #[test]
    fn style_is_commented_when_stats_back_it() {
        let mut engine = NarrativeEngine::new();
        let home = TeamNarrative::new("Río Plate").with_style(TeamStyle::Presion);
        let lines = engine.observe(&context(1200.0).with_home_team(home).with_fouls(6, 0));
        assert!(
            categories(&lines).contains(&NarrativeCategory::Style),
            "{lines:?}"
        );
    }

    #[test]
    fn tournament_data_produces_tournament_line() {
        let mut engine = NarrativeEngine::new();
        let home = TeamNarrative::new("Río Plate")
            .with_position(3)
            .with_points(17)
            .with_recent_results([MatchOutcome::Win, MatchOutcome::Draw, MatchOutcome::Loss])
            .with_streak(2);
        let context = context(0.0)
            .with_home_team(home)
            .with_tournament(TournamentNarrative::new("Semifinal").with_name("Copa"));
        let lines = engine.observe(&context);
        let line = lines
            .iter()
            .find(|line| line.category == NarrativeCategory::Tournament)
            .expect("el torneo debe comentarse");
        assert!(line.text.contains("Río Plate"), "{}", line.text);
        assert!(line.text.contains("Semifinal"), "{}", line.text);
    }

    #[test]
    fn events_have_priority_over_context() {
        let mut engine = NarrativeEngine::new();
        engine.set_max_lines(1);
        let context = context(1500.0)
            .with_fouls(8, 8)
            .with_events([StadiumEvent::Goal { home: true }]);
        let lines = engine.observe(&context);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].category, NarrativeCategory::Event);
        assert_eq!(lines[0].event, Some(StadiumEvent::Goal { home: true }));
        assert!(lines[0].text.contains("Río Plate"), "{}", lines[0].text);
    }

    #[test]
    fn events_are_always_narrated_even_if_repeated() {
        let mut engine = NarrativeEngine::new();
        let mut narrated = 0;
        for i in 0..6 {
            let lines =
                engine.observe(&context(120.0 + i as f32).with_events([StadiumEvent::Corner]));
            narrated += lines
                .iter()
                .filter(|line| line.category == NarrativeCategory::Event)
                .count();
        }
        assert_eq!(narrated, 6, "los hechos no se filtran por variedad");
    }

    #[test]
    fn consecutive_context_lines_do_not_repeat() {
        let mut engine = NarrativeEngine::new();
        let first = engine.observe(&context(1500.0).with_fouls(8, 8));
        let first_text = first
            .iter()
            .find(|line| line.category == NarrativeCategory::Roughness)
            .expect("la dureza se comenta")
            .text
            .clone();
        // Forzamos el cooldown a cero para que la categoría vuelva a dispararse.
        engine.cooldowns[NarrativeCategory::Roughness.index()] = 0.0;
        let second = engine.observe(&context(1502.0).with_fouls(8, 8));
        let second_text = second
            .iter()
            .find(|line| line.category == NarrativeCategory::Roughness)
            .expect("la dureza se comenta de nuevo")
            .text
            .clone();
        assert_ne!(first_text, second_text);
    }

    #[test]
    fn cooldown_blocks_repeated_category() {
        let mut engine = NarrativeEngine::new();
        let rough = context(1500.0).with_fouls(8, 8);
        assert!(categories(&engine.observe(&rough)).contains(&NarrativeCategory::Roughness));
        let lines = engine.observe(&context(1501.0).with_fouls(8, 8));
        assert!(
            !categories(&lines).contains(&NarrativeCategory::Roughness),
            "{lines:?}"
        );
        let cooldown = NarrativeCategory::Roughness.cooldown();
        let lines = engine.observe(&context(1500.0 + cooldown + 1.0).with_fouls(8, 8));
        assert!(
            categories(&lines).contains(&NarrativeCategory::Roughness),
            "{lines:?}"
        );
    }

    #[test]
    fn observation_output_and_history_are_bounded() {
        let mut engine = NarrativeEngine::new();
        engine.set_max_lines(2);
        for i in 0..40 {
            let lines = engine.observe(
                &context(900.0 + i as f32 * 5.0)
                    .with_possession(0.75, 0.25)
                    .with_fouls(8, 8)
                    .with_passes([60, 60], [30, 55])
                    .with_tempo(0.2),
            );
            assert!(lines.len() <= engine.max_lines());
        }
        assert!(engine.recent_texts.len() <= NARRATIVE_HISTORY);
    }

    #[test]
    fn same_context_sequence_is_deterministic() {
        let run = || {
            let mut engine = NarrativeEngine::new();
            let mut lines = Vec::new();
            for (clock, possession, fouls) in [
                (600.0, 0.5, 3),
                (700.0, 0.66, 6),
                (800.0, 0.4, 9),
                (900.0, 0.62, 13),
                (1000.0, 0.55, 15),
            ] {
                lines.extend(
                    engine.observe(
                        &context(clock)
                            .with_possession(possession, 1.0 - possession)
                            .with_fouls(fouls, fouls / 2)
                            .with_tempo(0.4),
                    ),
                );
            }
            lines
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn different_seeds_still_are_valid() {
        // La semilla cambia la variedad, no la validez del relato.
        let mut engine = NarrativeEngine::with_seed(7);
        let lines = engine.observe(&context(1500.0).with_fouls(8, 8));
        assert!(!lines.is_empty());
        assert_eq!(engine.observations(), 1);
    }

    #[test]
    fn clock_rewind_starts_a_new_match() {
        let mut engine = NarrativeEngine::new();
        engine.observe(&context(1500.0).with_fouls(8, 8));
        assert!(engine.cooldown_remaining(NarrativeCategory::Roughness) > 0.0);
        // Un reloj que vuelve atrás es otro partido: el motor se reinicia.
        engine.observe(&context(10.0));
        assert_eq!(engine.cooldown_remaining(NarrativeCategory::Roughness), 0.0);
        assert_eq!(engine.observations(), 1);
    }

    #[test]
    fn disabled_engine_observes_nothing() {
        let mut engine = NarrativeEngine::new();
        engine.set_enabled(false);
        assert!(engine.observe(&context(1500.0).with_fouls(8, 8)).is_empty());
        engine.set_enabled(true);
        assert!(!engine.observe(&context(1500.0).with_fouls(8, 8)).is_empty());
    }

    #[test]
    fn lines_are_staggered_for_the_hud() {
        let mut engine = NarrativeEngine::new();
        let lines = engine.observe(&context(1500.0).with_fouls(8, 8).with_possession(0.7, 0.3));
        assert!(lines.len() >= 2, "{lines:?}");
        assert!(lines[0].at < lines[1].at);
        assert!(lines[0].at >= 1500.0);
    }

    #[test]
    fn narrative_lines_never_read_raw_numbers() {
        let mut engine = NarrativeEngine::new();
        engine.set_max_lines(4);
        let home = TeamNarrative::new("Río Plate")
            .with_position(3)
            .with_points(17)
            .with_recent_results([MatchOutcome::Win, MatchOutcome::Draw, MatchOutcome::Loss])
            .with_streak(2);
        let away = TeamNarrative::new("Boca del Sur")
            .with_position(12)
            .with_points(8)
            .with_recent_results([MatchOutcome::Loss, MatchOutcome::Loss])
            .with_streak(-2);
        let base = context(1500.0)
            .with_scoreline(Scoreline::new(2, 1))
            .with_possession(0.68, 0.32)
            .with_fouls(8, 6)
            .with_cards([3, 1], [1, 0])
            .with_passes([60, 60], [30, 55])
            .with_tempo(0.2)
            .with_events([StadiumEvent::Goal { home: true }])
            .with_home_team(home)
            .with_away_team(away)
            .with_tournament(TournamentNarrative::new("Semifinal"));
        let mut texts = Vec::new();
        for i in 0..8 {
            let mut snapshot = base.clone();
            snapshot.clock = 1500.0 + i as f32 * 5.0;
            texts.extend(engine.observe(&snapshot).into_iter().map(|line| line.text));
        }
        assert!(!texts.is_empty());
        for text in texts {
            assert!(
                !text.chars().any(|c| c.is_ascii_digit()),
                "dato crudo en el relato: {text}"
            );
        }
    }

    #[test]
    fn form_is_spelled_out_in_words() {
        assert_eq!(form_words(&[]), "");
        assert_eq!(form_words(&[MatchOutcome::Win]), "una victoria");
        assert_eq!(
            form_words(&[MatchOutcome::Win, MatchOutcome::Draw]),
            "una victoria y un empate"
        );
        assert_eq!(
            form_words(&[MatchOutcome::Win, MatchOutcome::Draw, MatchOutcome::Loss]),
            "una victoria, un empate y una derrota"
        );
    }

    #[test]
    fn every_narrative_category_has_at_least_one_variant() {
        let keys_for = |category: NarrativeCategory| -> Vec<ContextKey> {
            let mut keys = Vec::new();
            if category == NarrativeCategory::Tournament {
                keys.extend([
                    ContextKey::TournamentRound,
                    ContextKey::TournamentTable,
                    ContextKey::TournamentForm,
                    ContextKey::TournamentStreak,
                ]);
                return keys;
            }
            if category == NarrativeCategory::Passing {
                keys.extend([ContextKey::PassingLow, ContextKey::PassingHigh]);
                return keys;
            }
            if category == NarrativeCategory::Style {
                keys.extend([
                    ContextKey::StylePresion,
                    ContextKey::StylePosesion,
                    ContextKey::StylePelotazo,
                    ContextKey::StyleContraataque,
                ]);
                return keys;
            }
            keys.push(match category {
                NarrativeCategory::Momentum => ContextKey::Momentum,
                NarrativeCategory::Roughness => ContextKey::Roughness,
                NarrativeCategory::Possession => ContextKey::Possession,
                NarrativeCategory::Boredom => ContextKey::Boredom,
                NarrativeCategory::Event => unreachable!("los eventos usan StadiumEvent"),
                NarrativeCategory::Tournament
                | NarrativeCategory::Passing
                | NarrativeCategory::Style => unreachable!("ya se resolvieron"),
            });
            keys
        };
        for category in NarrativeCategory::ALL {
            if category == NarrativeCategory::Event {
                // Los hechos puntuales salen de los pools de StadiumEvent.
                for event in StadiumEvent::ALL {
                    assert!(!lines::event_variants(event).is_empty(), "{event:?}");
                }
                continue;
            }
            let keys = keys_for(category);
            assert!(
                keys.iter()
                    .any(|key| !lines::context_variants(*key).is_empty()),
                "{category:?} no tiene ninguna variante"
            );
        }
    }

    #[test]
    fn context_lines_render_every_placeholder() {
        let home = TeamNarrative::new("Río Plate")
            .with_position(3)
            .with_points(17)
            .with_recent_results([MatchOutcome::Win, MatchOutcome::Draw, MatchOutcome::Loss])
            .with_streak(2)
            .with_style(TeamStyle::Presion);
        let away = TeamNarrative::new("Boca del Sur")
            .with_position(12)
            .with_points(8)
            .with_recent_results([MatchOutcome::Loss, MatchOutcome::Loss])
            .with_streak(-2)
            .with_style(TeamStyle::Contraataque);
        let context = context(1500.0)
            .with_possession(0.68, 0.32)
            .with_fouls(8, 6)
            .with_cards([3, 1], [1, 0])
            .with_passes([60, 60], [30, 55])
            .with_tempo(0.2)
            .with_home_team(home)
            .with_away_team(away)
            .with_tournament(TournamentNarrative::new("Semifinal"));
        let mut engine = NarrativeEngine::new();
        engine.set_max_lines(8);
        let lines = engine.observe(&context);
        assert!(!lines.is_empty());
        for line in lines {
            assert!(
                !line.text.contains('{') && !line.text.contains('}'),
                "placeholder sin completar: {}",
                line.text
            );
        }
    }

    #[test]
    fn tournament_form_line_uses_articles() {
        let mut engine = NarrativeEngine::new();
        let team = TeamNarrative::new("Río Plate").with_recent_results([
            MatchOutcome::Win,
            MatchOutcome::Draw,
            MatchOutcome::Loss,
        ]);
        let context = context(600.0)
            .with_home_team(team)
            .with_tournament(TournamentNarrative::new(""));
        let line = engine
            .tournament_line(&context)
            .expect("hay últimos resultados para contar");
        assert!(
            line.contains("una victoria") && line.contains("un empate"),
            "{line}"
        );
    }

    #[test]
    fn possession_percentages_are_complementary_and_never_both_full() {
        for (home, away) in [
            (0.5, 0.5),
            (0.68, 0.32),
            (0.999, 0.001),
            (1.0, 0.0),
            (0.0, 1.0),
            (70.0, 30.0),
            (0.0, 0.0),
            (f32::NAN, 0.5),
            (-5.0, 10.0),
        ] {
            let context =
                NarrativeContext::new("Río Plate", "Boca del Sur").with_possession(home, away);
            let (h, a) = context.possession_percent_pair();
            assert_eq!(h + a, 100, "{home}/{away} dio {h}/{a}");
            assert!(h < 100 && a < 100, "nunca 100/100: {h}/{a}");
            assert_eq!(context.possession_percent(Side::Home), h);
            assert_eq!(context.possession_percent(Side::Away), a);
        }
    }

    #[test]
    fn possession_line_names_only_the_dominant_team() {
        let mut engine = NarrativeEngine::new();
        let context = context(1200.0).with_possession(0.68, 0.32);
        let mut lines = Vec::new();
        for i in 0..6 {
            let mut snapshot = context.clone();
            snapshot.clock += i as f32;
            lines.extend(engine.observe(&snapshot));
        }
        let possession: Vec<&CommentaryLine> = lines
            .iter()
            .filter(|line| line.category == NarrativeCategory::Possession)
            .collect();
        assert!(!possession.is_empty());
        for line in possession {
            assert!(line.text.contains("Río Plate"), "{}", line.text);
            assert!(
                !line.text.contains("Boca del Sur"),
                "la frase de posesión nombra solo al que domina: {}",
                line.text
            );
            assert!(
                !line.text.contains("cien por ciento"),
                "la posesión se acota por debajo del 100: {}",
                line.text
            );
        }
    }

    #[test]
    fn passing_line_never_claims_full_accuracy() {
        let mut engine = NarrativeEngine::new();
        // Cuarenta de cuarenta para cada equipo: el caso que decía 99%.
        let perfect = context(1200.0).with_passes([40, 40], [40, 40]);
        for _ in 0..8 {
            // Sin cifra respaldada no hay frase de pases: todas llevan número
            // y el resumen mostraría cien por ciento.
            assert_eq!(engine.passing_line(&perfect), None);
        }
        // Un equipo perfecto y otro flojo: se habla del flojo, sin cifras del
        // perfecto que no se puedan respaldar.
        let mixed = context(1200.0).with_passes([40, 40], [40, 20]);
        let text = engine.passing_line(&mixed).expect("el flojo se comenta");
        assert!(text.contains("Boca del Sur"), "{text}");
        assert!(!text.contains("cien por ciento"), "{text}");
        assert!(
            text.matches("por ciento").count() <= 1,
            "un solo porcentaje por frase: {text}"
        );
    }

    #[test]
    fn passing_percentage_comes_from_real_counts() {
        let mut engine = NarrativeEngine::new();
        // Veinte completados de cuarenta intentados: cincuenta por ciento.
        let context = context(1200.0).with_passes([40, 40], [20, 20]);
        let text = engine
            .passing_line(&context)
            .expect("hay muestra suficiente para criticar");
        assert!(
            text.contains("cincuenta por ciento")
                || (text.contains("veinte") && text.contains("cuarenta")),
            "el número sale del dato real: {text}"
        );
    }

    #[test]
    fn passing_line_is_omitted_without_reliable_data() {
        let mut engine = NarrativeEngine::new();
        // Un equipo con pocos intentos: no se juzga la precisión del partido.
        assert_eq!(
            engine.passing_line(&context(1200.0).with_passes([35, 5], [35, 5])),
            None
        );
        // Completados > intentados: dato roto, no se inventa un porcentaje.
        assert_eq!(
            engine.passing_line(&context(1200.0).with_passes([40, 40], [50, 50])),
            None
        );
        // Sin intentos de un lado tampoco hay frase de pases.
        assert_eq!(
            engine.passing_line(&context(1200.0).with_passes([80, 0], [60, 0])),
            None
        );
        // Sin pases no se inventa un 100%.
        assert_eq!(engine.passing_line(&context(1200.0)), None);
    }

    #[test]
    fn no_line_ever_says_cien_por_ciento_twice() {
        let mut engine = NarrativeEngine::new();
        engine.set_max_lines(4);
        let base = context(1500.0)
            .with_possession(1.0, 0.0)
            .with_passes([40, 40], [40, 40])
            .with_fouls(8, 8)
            .with_tempo(0.2)
            .with_events([StadiumEvent::Goal { home: true }]);
        for i in 0..12 {
            let mut snapshot = base.clone();
            snapshot.clock = 1500.0 + i as f32 * 5.0;
            for line in engine.observe(&snapshot) {
                assert!(
                    line.text.matches("cien por ciento").count() <= 1,
                    "frase numéricamente imposible: {}",
                    line.text
                );
            }
        }
    }
}
