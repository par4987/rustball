//! Modo carrera offline multi-temporada.
//!
//! La carrera no reimplementa competiciones: [`rb_comp::Season`] es la única
//! fuente de verdad de fixtures, tablas, llaves y campeones. [`Career`] agrega
//! encima lo que un modo carrera necesita: avance por jornadas, mercado de
//! pases, presupuesto, objetivos de la dirigencia y el pasaje de temporada
//! (ascensos/descensos, premios y nueva temporada).
//!
//! Decisiones tomadas (el diseño no cierra estos puntos):
//!
//! - Una jornada es una fecha del calendario: se juegan todos los partidos
//!   programados ese día en todas las competiciones de la temporada, igual que
//!   en un fin de semana real.
//! - Los partidos de la fecha se simulan con [`rb_sim::quick_simulate`]
//!   (marcador rápido y determinista), salvo el del equipo propio cuando la
//!   carrera se juega con planes tácticos: ese usa el motor detallado de
//!   `rb-sim`. Si el jugador disputa su partido en la ventana, el marcador
//!   jugado se inyecta y no se vuelve a simular. Si una serie eliminatoria
//!   queda empatada se reintenta con una tanda de penales determinista, porque
//!   `Season` exige un ganador.
//! - El mercado usa el presupuesto del club (`Team::budget`): comprar cuesta el
//!   [`player_value`] del jugador (un agente libre paga solo una prima del 25%)
//!   y vender acredita el 90% del valor (el resto queda para el representante).
//! - El plantel no baja de [`CAREER_MIN_SQUAD`] ni supera el `max_squad` de las
//!   reglas de la liga.
//! - La reputación de la carrera arranca en la del club y sube/baja según los
//!   resultados y objetivos cumplidos; también se refleja en `Team::reputation`.
//! - Al cerrar la temporada se aplican ascensos/descensos a las competiciones
//!   del mundo. La clasificación a copa que calcula `Season::finish` se guarda
//!   en [`BoardReview::cup_qualified`]/[`Career::qualified_for_cup`] y alimenta
//!   premios y reputación, pero la carrera no reescribe las listas de equipos
//!   de las competiciones: son datos del mundo, editables por el usuario.
//! - No hay azar escondido: todo sale de las semillas que reciben los métodos,
//!   así que la misma semilla reproduce exactamente la misma carrera.
//! - Economía: al cerrar la temporada se acreditan ingresos (taquilla/TV según
//!   reputación), se descuentan los sueldos del plantel y recién después se
//!   suma el premio de la dirigencia. Si los sueldos superan ingresos + premio,
//!   el presupuesto del club baja.
//! - Contratos: cada jugador tiene años restantes y sueldo por temporada. Al
//!   vencer quedan libres, salvo que el plantel esté en el mínimo (renovación
//!   automática). Renovar paga una prima de medio sueldo anual.
//! - Lesiones y sanciones: se sortean por fecha con un RNG sembrado por partido;
//!   mientras haya bajas el equipo pierde goles (cada dos jugadores faltantes,
//!   máximo 3). Una lesión de k partidos hace perder k fechas.
//! - Premios individuales: MVP, goleador y mejor joven salen de repartir los
//!   goles de cada equipo entre su plantel con RNG determinista (ver
//!   [`crate::awards`]).
//! - Ofertas de trabajo: en la pretemporada el técnico puede cambiar de club;
//!   aceptar rearma el calendario con el nuevo equipo y conserva el historial.
//! - Persistencia: [`Career`] y [`CareerSave`] (mundo + carrera) se serializan
//!   a JSON legible en `saves/careers/`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rb_comp::{
    apply_international_changes, CompetitionId, LeagueTable, MatchResult, Season, SeasonConfig,
    SeasonReport, TableEntry,
};
use rb_core::json::Json;
use rb_core::rng::Rng;
use rb_core::time::GameDate;
use rb_data::{CompetitionKind, CompetitionRules, Player, PlayerId, TeamId, World};
use rb_data::jsonable::Jsonable;
use rb_data::lifecycle::{
    LifecycleConfig, PlayerLifecycle, RetirementRecord, YouthIntake,
};
use rb_sim::{quick_simulate, MatchInjury};

use crate::awards::{league_awards, SeasonAwards};
use crate::editor::AttributeKind;
use crate::career_events::{
    adjust_board_confidence, board_confidence_for_result, board_confidence_for_review,
    board_confidence_label, developable_players, generate_national_offers,
    individual_injury_risk, individual_gain, talk_effect, talk_text, CoachingStaff,
    IndividualFocus, IndividualPlan, IndividualTrainingBook, MatchMood, NationalOffer,
    TalkOutcome, TalkVenue, TeamTalkTone, TrainingFocus, TrainingIntensity,
    BOARD_CONFIDENCE_MAX, BOARD_CONFIDENCE_MIN, BOARD_CONFIDENCE_START,
    INDIVIDUAL_FOCUSES, INDIVIDUAL_TRAINING_SLOTS, TRAINING_INTENSITIES,
};
use crate::coach::{CoachMode, CoachSettings};
use crate::contracts::{
    availability_penalty, player_wage, renewal_wage, Contract, ContractBook, Injury, SquadStatus,
    CONTRACT_MAX_YEARS, DEFAULT_RED_SUSPENSION,
};
use crate::gameplan::GamePlanBook;
use crate::match_mode::{shootout, simulate_match_with_plans};
use crate::national::{self, InjectedResult, NationalRecord};
use crate::save::sanitize_name;
use crate::transfers::{
    ai_free_agent_round, ai_release_surplus, ai_transfer_round, asking_price,
    generate_incoming_offers, negotiate_contract, negotiate_fee, performance_index,
    ContractDemand, ContractOffer, FeeReply, LoanDeal, NegotiationReply, OfferKind, OfferStatus,
    PendingRenewal, PendingTransfer, TransferMarket, TransferOffer, TransferWindow,
    LOAN_FEE_PERCENT, LOAN_WAGE_SHARE, MAX_AI_DEALS, MAX_INCOMING_OFFERS, MAX_SQUAD_TARGET,
};

// ---------------------------------------------------------------------------
// Constantes
// ---------------------------------------------------------------------------

/// Tamaño mínimo del plantel: 11 titulares + banco corto.
pub const CAREER_MIN_SQUAD: usize = 16;
/// Jugadores que se muestran en el mercado (los agentes libres van primero).
pub const CAREER_MARKET_LIMIT: usize = 20;
/// Porcentaje del valor que recibe el club al vender.
const SELL_FEE_PERCENT: u32 = 90;
/// Prima de fichaje de un agente libre (porcentaje del valor).
const FREE_AGENT_FEE_PERCENT: u32 = 25;
/// Años del contrato que firma un fichaje nuevo.
pub const CAREER_SIGNING_YEARS: u8 = 3;
/// Años de contrato inicial del técnico.
pub const CAREER_MANAGER_START_YEARS: u8 = 2;
/// Años que se firman al renovar a un jugador.
pub const CAREER_RENEWAL_YEARS: u8 = 3;
/// Ingreso base de una temporada (taquilla, TV, camiseta) que paga los sueldos.
///
/// Un plantel de 30 jugadores con los atributos del mundo actual cuesta unos
/// 20 000 de sueldos por temporada: el ingreso base tiene que cubrirlo para que
/// el premio de la dirigencia sea ganancia y no rescate.
pub const CAREER_BASE_INCOME: u32 = 9_000;
/// Ingreso extra por punto de reputación del club.
pub const CAREER_INCOME_PER_REPUTATION: u32 = 150;
/// Ofertas de trabajo que se muestran como máximo.
pub const CAREER_JOB_OFFER_LIMIT: usize = 3;
/// Subdirectorio de `saves/` donde viven las carreras guardadas.
pub const CAREER_SAVE_SUBDIR: &str = "careers";

/// Configuración del ciclo de vida de los planteles en la carrera.
///
/// La cantera persigue el mínimo de plantel de la carrera y respeta el mismo
/// tope de jugadores que el mercado.
fn career_lifecycle_config() -> LifecycleConfig {
    LifecycleConfig {
        min_squad: CAREER_MIN_SQUAD as u8,
        ..LifecycleConfig::standard()
    }
}

// ---------------------------------------------------------------------------
// Tipos públicos del modo carrera
// ---------------------------------------------------------------------------

/// Partido ya jugado dentro de la carrera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CareerMatch {
    /// Jornada (fecha del calendario) en la que se jugó.
    pub round: usize,
    pub home: TeamId,
    pub away: TeamId,
    pub home_goals: u8,
    pub away_goals: u8,
}

impl CareerMatch {
    pub fn scoreline(&self) -> String {
        format!("{} - {}", self.home_goals, self.away_goals)
    }
}

/// Resumen de una temporada terminada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CareerSeasonSummary {
    pub season: i32,
    pub position: usize,
    pub champion: TeamId,
    /// Campeón de la copa principal, si la hubo.
    pub cup_champion: Option<TeamId>,
    pub points: u32,
    pub played: u32,
    /// Premios individuales de la liga en esa temporada.
    pub awards: SeasonAwards,
}

impl CareerSeasonSummary {
    pub fn label(&self, world: &World) -> String {
        format!(
            "T{} · {}º · {} pts · campeón {}",
            self.season,
            self.position,
            self.points,
            crate::text::team_short(world, self.champion)
        )
    }
}

/// Objetivo que pone la dirigencia para la temporada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BoardObjective {
    /// Terminar entre los primeros `n` de la liga.
    FinishTop(usize),
    /// No descender de división.
    AvoidRelegation,
    /// Ganar la copa.
    WinCup,
}

impl BoardObjective {
    pub fn label(self) -> String {
        match self {
            BoardObjective::FinishTop(limit) => format!("Terminar entre los primeros {limit}"),
            BoardObjective::AvoidRelegation => "No descender".into(),
            BoardObjective::WinCup => "Ganar la copa".into(),
        }
    }
}

/// Premio que otorga la dirigencia al cerrar la temporada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoardAward {
    /// Dinero que se suma al presupuesto del club.
    pub budget: u32,
    /// Cambio de reputación (puede ser negativo).
    pub reputation: i8,
}

/// Evaluación de fin de temporada que ve el jugador y queda en el historial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardReview {
    pub season: i32,
    pub position: usize,
    pub champion: TeamId,
    pub cup_champion: Option<TeamId>,
    pub objectives: Vec<BoardObjective>,
    /// Un `bool` por objetivo, en el mismo orden.
    pub met: Vec<bool>,
    pub promoted: bool,
    pub relegated: bool,
    /// Clasificó a copa para la próxima temporada.
    pub cup_qualified: bool,
    pub budget_award: u32,
    pub reputation_change: i8,
    /// Sueldos del plantel descontados en la temporada.
    pub wage_bill: u32,
    /// Ingresos de la temporada (taquilla/TV) que compensan los sueldos.
    pub season_income: u32,
    /// Reacción de la dirigencia en texto.
    pub board_message: String,
}

impl BoardReview {
    pub fn met_count(&self) -> usize {
        self.met.iter().filter(|met| **met).count()
    }

    pub fn all_met(&self) -> bool {
        !self.met.is_empty() && self.met.iter().all(|met| *met)
    }

    pub fn summary(&self) -> String {
        format!(
            "temporada {}: puesto {} · objetivos {}/{} · presupuesto +{} · reputación {:+} · sueldos {} · ingresos {}",
            self.season,
            self.position,
            self.met_count(),
            self.objectives.len(),
            self.budget_award,
            self.reputation_change,
            self.wage_bill,
            self.season_income
        )
    }

    /// ¿La dirigencia quedó conforme?
    pub fn board_happy(&self) -> bool {
        self.all_met()
    }
}

/// Título ganado por el club de la carrera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CareerTrophy {
    pub season: i32,
    pub competition: CompetitionId,
    pub name: String,
}

impl CareerTrophy {
    pub fn label(&self) -> String {
        format!("T{} · {}", self.season, self.name)
    }
}

/// Oferta de trabajo para el técnico (cambio de club).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobOffer {
    pub club: TeamId,
    pub competition: CompetitionId,
    pub wage: u32,
    pub years: u8,
    pub prestige: u8,
}

impl JobOffer {
    pub fn quality(&self) -> u32 {
        self.prestige as u32 * 5 + self.wage / 50
    }

    pub fn label(&self, world: &World) -> String {
        format!(
            "{} · {} · prestigio {} · sueldo {} · {} años",
            crate::text::team_name(world, self.club),
            world
                .competition(self.competition)
                .map(|competition| competition.name.clone())
                .unwrap_or_else(|| "sin liga".into()),
            self.prestige,
            self.wage,
            self.years
        )
    }
}

/// Récords históricos de la carrera (se recalculan del historial).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CareerRecords {
    /// Mejor puesto y temporada en que se logró.
    pub best_position: Option<(i32, usize)>,
    /// Máxima puntuación y temporada.
    pub most_points: Option<(i32, u32)>,
    /// Goleador histórico de la liga en la carrera: jugador, goles y temporada.
    pub top_scorer: Option<(PlayerId, u32, i32)>,
    /// Títulos del club como técnico.
    pub titles: usize,
}

/// Fila del mercado de pases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarketEntry {
    pub player: PlayerId,
    /// Club actual; `None` si es agente libre.
    pub club: Option<TeamId>,
    /// Costo de fichaje (prima incluida si es agente libre).
    pub cost: u32,
    pub free_agent: bool,
}

/// Estado de una carrera.
///
/// `season` es el año/número de temporada visible; el calendario, las tablas y
/// las llaves viven en `season_state` ([`rb_comp::Season`]).
#[derive(Debug, Clone)]
pub struct Career {
    pub team: TeamId,
    /// Liga en la que juega el equipo (cambia con ascensos/descensos).
    pub competition: CompetitionId,
    pub season: i32,
    /// Jornadas jugadas (contador derivado del avance del calendario).
    pub round: usize,
    /// Registro liviano de partidos jugados para la UI y el historial; el estado
    /// oficial de cada partido vive en `season_state`.
    pub results: Vec<CareerMatch>,
    pub finished: bool,
    pub history: Vec<CareerSeasonSummary>,
    pub reviews: Vec<BoardReview>,
    /// Objetivos de la dirigencia para la temporada en curso.
    pub objectives: Vec<BoardObjective>,
    /// Reputación de la carrera (1..99).
    pub reputation: u8,
    /// Copa principal del mundo, si hay.
    pub cup: Option<CompetitionId>,
    /// La dirigencia considera clasificado al equipo a copa para esta temporada.
    pub qualified_for_cup: bool,
    /// Contratos del plantel: años restantes y sueldo por temporada.
    pub contracts: ContractBook,
    /// Años restantes del contrato del técnico.
    pub manager_years: u8,
    /// Sueldo del técnico por temporada (lo paga la dirigencia, no el club).
    pub manager_wage: u32,
    /// Lesiones, sanciones y amarillas del plantel en la temporada.
    pub status: SquadStatus,
    /// Títulos del club ganados durante la carrera.
    pub trophies: Vec<CareerTrophy>,
    /// Ofertas de trabajo para la pretemporada siguiente.
    pub job_offers: Vec<JobOffer>,
    /// Últimas noticias del plantel (lesiones, sanciones, libres).
    pub last_news: Vec<String>,
    /// Mercado de pases: ventana, ofertas, cesiones, contraofertas y contabilidad.
    pub market: TransferMarket,
    /// Partidos jugados por cada jugador del plantel en la temporada.
    pub appearances: BTreeMap<PlayerId, u32>,
    /// Desarrollo, retiros y cantera de los planteles (incluye el techo de
    /// potencial de cada jugador).
    pub lifecycle: PlayerLifecycle,
    /// Última camada de juveniles del club del usuario.
    pub last_intake: Option<YouthIntake>,
    /// Retiros del club del usuario en la última temporada cerrada.
    pub last_retirements: Vec<RetirementRecord>,
    /// Enfoque de entrenamiento semanal; `None` en guardados viejos (sin plan).
    pub training_focus: Option<TrainingFocus>,
    /// Planes de entrenamiento individual por jugador (cupos limitados).
    pub individual_training: IndividualTrainingBook,
    /// Moral del plantel (-10..10).
    pub morale: i16,
    /// Confianza de la dirigencia en el proyecto (0..100).
    pub board_confidence: i16,
    /// Cuerpo técnico y su familiaridad con el club.
    pub staff: CoachingStaff,
    /// Ofertas para dirigir selecciones nacionales.
    pub national_offers: Vec<NationalOffer>,
    /// Selección nacional que dirige el técnico, si aceptó una oferta.
    pub national_team: Option<TeamId>,
    /// Historial de la selección dirigida, agregado por temporada. Separado
    /// del historial del club.
    pub national_records: Vec<NationalRecord>,
    /// Títulos ganados con selecciones, separados de los del club.
    pub national_trophies: Vec<CareerTrophy>,
    /// Última charla dada.
    pub last_talk: Option<TalkOutcome>,
    /// Jornada de la última charla: se permite una por jornada.
    pub last_talk_round: Option<usize>,
    season_state: Season,
    seed: u64,
}

impl Career {
    /// Crea una carrera para `team` en la primera liga que lo incluya.
    pub fn new(world: &World, team: TeamId, seed: u64) -> Result<Self, String> {
        if world.team(team).is_none() {
            return Err("equipo inexistente".into());
        }
        let competition = world
            .competitions
            .values()
            .find(|competition| competition.is_league() && competition.teams.contains(&team))
            .or_else(|| {
                world.competitions.values().find(|competition| {
                    competition.teams.contains(&team) && competition.teams.len() >= 2
                })
            })
            .ok_or("ese equipo no juega ninguna competición")?
            .id;

        let season_number = world.meta.season;
        let config = SeasonConfig {
            start: GameDate::new(season_number, 7, 1),
            ..SeasonConfig::default()
        };
        let season_state = Season::from_world(world, season_number, config)?;
        let cup = world
            .competitions
            .values()
            .find(|competition| competition.kind == CompetitionKind::Cup)
            .map(|competition| competition.id);
        let reputation = world.team(team).map(|club| club.reputation).unwrap_or(50);
        let objectives = board_objectives(world, team, competition);
        let contracts = initial_contracts(world, team, seed);
        let mut market = TransferMarket::new();
        market.window = TransferWindow::for_round(0, 0);
        market.incoming = generate_incoming_offers(
            world,
            team,
            &contracts,
            seed,
            season_number,
            0,
            MAX_INCOMING_OFFERS,
        );
        let lifecycle = PlayerLifecycle::new(career_lifecycle_config());
        Ok(Self {
            team,
            competition,
            season: season_number,
            round: 0,
            results: Vec::new(),
            finished: false,
            history: Vec::new(),
            reviews: Vec::new(),
            objectives,
            reputation,
            cup,
            qualified_for_cup: false,
            contracts,
            manager_years: CAREER_MANAGER_START_YEARS,
            manager_wage: 200 + reputation as u32 * 4,
            status: SquadStatus::new(),
            trophies: Vec::new(),
            job_offers: Vec::new(),
            last_news: Vec::new(),
            market,
            appearances: BTreeMap::new(),
            lifecycle,
            last_intake: None,
            last_retirements: Vec::new(),
            // El plan físico es el más neutro de los cinco para arrancar.
            training_focus: Some(TrainingFocus::Physical),
            individual_training: IndividualTrainingBook::new(),
            morale: 0,
            board_confidence: BOARD_CONFIDENCE_START,
            staff: CoachingStaff::sample(seed, team),
            national_offers: Vec::new(),
            national_team: None,
            national_records: Vec::new(),
            national_trophies: Vec::new(),
            last_talk: None,
            last_talk_round: None,
            season_state,
            seed,
        })
    }

    // -- consultas de la temporada ----------------------------------------

    /// Motor de temporada compartido (fuente de verdad de fixtures y tablas).
    pub fn season_state(&self) -> &Season {
        &self.season_state
    }

    pub fn rules(&self, world: &World) -> CompetitionRules {
        world
            .competition(self.competition)
            .map(|competition| competition.rules.clone())
            .unwrap_or_default()
    }

    pub fn team_ids(&self, world: &World) -> Vec<TeamId> {
        world
            .competition(self.competition)
            .map(|competition| competition.teams.clone())
            .unwrap_or_default()
    }

    /// Tabla de la liga actual, mantenida por `rb-comp`.
    pub fn table(&self, world: &World) -> LeagueTable {
        if let Some(table) = self.season_state.table(self.competition, 0) {
            return table.clone();
        }
        // Respaldo (no debería pasar): tabla vacía con los equipos de la liga.
        LeagueTable::new(&self.team_ids(world), &self.rules(world))
    }

    /// Puesto del equipo del jugador (0 si no está en la tabla).
    pub fn position(&self, _world: &World) -> usize {
        self.season_state
            .table(self.competition, 0)
            .and_then(|table| table.position_of(self.team))
            .unwrap_or(0)
    }

    /// Tabla ordenada de una competición de la temporada (para la UI y tests).
    pub fn standings(&self, competition: CompetitionId) -> Vec<TableEntry> {
        self.season_state
            .standings(competition, 0)
            .map(|entries| entries.into_iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Fechas pendientes de jugar, ordenadas.
    fn pending_dates(&self) -> BTreeSet<GameDate> {
        self.season_state
            .competitions
            .iter()
            .flat_map(|competition| competition.matches.iter())
            .filter(|m| m.result.is_none())
            .map(|m| m.date)
            .collect()
    }

    /// Próxima fecha a jugar.
    pub fn next_date(&self) -> Option<GameDate> {
        self.pending_dates().into_iter().next()
    }

    /// Próximo partido del equipo de la carrera, si queda alguno. Es la previa
    /// que usan los menús para mostrar el rival antes de avanzar la jornada.
    pub fn next_match(&self) -> Option<rb_comp::SeasonMatch> {
        self.season_state.next_match(self.team).cloned()
    }

    /// Próximo partido de `team` con la competición y el índice que ocupa en la
    /// temporada compartida.
    ///
    /// Es la base de [`Career::next_match_fixture`] (club) y de
    /// [`Career::next_national_fixture`] (selección dirigida).
    pub fn fixture_for(
        &self,
        team: TeamId,
    ) -> Option<(CompetitionId, usize, rb_comp::SeasonMatch)> {
        let mut best: Option<(CompetitionId, usize, rb_comp::SeasonMatch)> = None;
        for competition in &self.season_state.competitions {
            for (index, scheduled) in competition.matches.iter().enumerate() {
                if scheduled.result.is_some() || !scheduled.involves(team) {
                    continue;
                }
                let better = match &best {
                    Some((_, _, current)) => scheduled.date < current.date,
                    None => true,
                };
                if better {
                    best = Some((competition.id, index, scheduled.clone()));
                }
            }
        }
        best
    }

    /// Próximo partido del equipo con la competición y el índice que ocupa en
    /// la temporada compartida. Permite inyectar el resultado jugado en la
    /// ventana (ver [`Career::play_next_round_with_plans_and_result`]).
    pub fn next_match_fixture(&self) -> Option<(CompetitionId, usize, rb_comp::SeasonMatch)> {
        self.fixture_for(self.team)
    }

    /// Rival del próximo partido (el otro equipo del encuentro).
    pub fn next_rival(&self) -> Option<TeamId> {
        let next = self.next_match()?;
        Some(if next.home == self.team {
            next.away
        } else {
            next.home
        })
    }

    /// Jornadas totales estimadas: jugadas + fechas pendientes.
    pub fn total_rounds(&self) -> usize {
        self.round + self.pending_dates().len()
    }

    /// ¿Se jugó todo? (incluye partidos por el tercer puesto).
    fn season_finished(&self) -> bool {
        self.pending_dates().is_empty() && self.season_state.is_complete()
    }

    pub fn league_champion(&self) -> Option<TeamId> {
        self.season_state.champion(self.competition)
    }

    pub fn cup_champion(&self) -> Option<TeamId> {
        self.cup.and_then(|cup| self.season_state.champion(cup))
    }

    /// División actual del equipo (1 = primera).
    pub fn division(&self, world: &World) -> u8 {
        world
            .competition(self.competition)
            .map(|competition| competition.level.max(1))
            .unwrap_or(1)
    }

    // -- avance de la temporada -------------------------------------------

    /// Juega la fecha actual (todos sus partidos) y avanza una jornada.
    pub fn play_next_round(
        &mut self,
        world: &mut World,
        seed: u64,
    ) -> Result<Vec<CareerMatch>, String> {
        self.play_next_round_inner(world, seed, None, CoachSettings::default(), None, &[])
    }

    /// Como [`Career::play_next_round`], pero con los planes tácticos del
    /// usuario: el partido del equipo de la carrera se juega con el motor
    /// detallado para que las instrucciones y órdenes influyan; el resto de la
    /// fecha sigue con la simulación rápida. `coach` decide si el rival usa el
    /// entrenador dinámico (activado por defecto en carrera).
    pub fn play_next_round_with_plans(
        &mut self,
        world: &mut World,
        seed: u64,
        plans: &GamePlanBook,
        coach: CoachSettings,
    ) -> Result<Vec<CareerMatch>, String> {
        self.play_next_round_inner(world, seed, Some(plans), coach, None, &[])
    }

    /// Como [`Career::play_next_round_with_plans`], pero inyecta el resultado
    /// del partido del equipo propio jugado fuera de la carrera (la ventana):
    /// ese marcador se registra tal cual y el resto de la fecha se simula.
    /// `injected` identifica el partido con la competición e índice de
    /// [`Career::next_match_fixture`]; si no coincide con la fecha en curso se
    /// ignora.
    pub fn play_next_round_with_plans_and_result(
        &mut self,
        world: &mut World,
        seed: u64,
        plans: &GamePlanBook,
        coach: CoachSettings,
        injected: Option<(CompetitionId, usize, MatchResult)>,
    ) -> Result<Vec<CareerMatch>, String> {
        let injected = injected.map(|(competition, index, result)| InjectedResult {
            team: self.team,
            competition,
            index,
            result,
        });
        self.play_next_round_with_window_result(world, seed, plans, coach, injected)
    }

    /// Como [`Career::play_next_round_with_plans`], pero acepta el resultado de
    /// un partido jugado en la ventana para el club **o** para la selección
    /// dirigida ([`InjectedResult`]).
    pub fn play_next_round_with_window_result(
        &mut self,
        world: &mut World,
        seed: u64,
        plans: &GamePlanBook,
        coach: CoachSettings,
        injected: Option<InjectedResult>,
    ) -> Result<Vec<CareerMatch>, String> {
        self.play_next_round_inner(world, seed, Some(plans), coach, injected, &[])
    }

    /// Como [`Career::play_next_round_with_window_result`], pero además
    /// registra en el parte médico las lesiones producidas en el partido
    /// jugado en la ventana.
    pub fn play_next_round_with_window_result_and_injuries(
        &mut self,
        world: &mut World,
        seed: u64,
        plans: &GamePlanBook,
        coach: CoachSettings,
        injected: Option<InjectedResult>,
        injuries: &[MatchInjury],
    ) -> Result<Vec<CareerMatch>, String> {
        self.play_next_round_inner(world, seed, Some(plans), coach, injected, injuries)
    }

    fn play_next_round_inner(
        &mut self,
        world: &mut World,
        seed: u64,
        plans: Option<&GamePlanBook>,
        coach: CoachSettings,
        injected: Option<InjectedResult>,
        injuries: &[MatchInjury],
    ) -> Result<Vec<CareerMatch>, String> {
        if self.finished {
            return Err("la temporada ya terminó".into());
        }
        let date = self.next_date().ok_or("no hay más fechas")?;
        let mut pending: Vec<(CompetitionId, usize)> = Vec::new();
        for competition in &self.season_state.competitions {
            for (index, scheduled) in competition.matches.iter().enumerate() {
                if scheduled.result.is_none() && scheduled.date == date {
                    pending.push((competition.id, index));
                }
            }
        }
        if pending.is_empty() {
            return Err("la fecha no tiene partidos pendientes".into());
        }

        let mut played = Vec::new();
        let mut availability_news: Vec<String> = Vec::new();
        for (ordinal, (competition, index)) in pending.into_iter().enumerate() {
            let scheduled = self
                .season_state
                .match_at(competition, index)
                .cloned()
                .ok_or("partido inexistente en la temporada")?;
            let rules = world
                .competition(competition)
                .map(|competition| competition.rules.clone())
                .unwrap_or_default();
            let match_seed = match_seed(seed ^ self.seed, self.round, competition, index, ordinal);
            // El partido propio ya se jugó fuera (ventana): se usa tal cual.
            let from_window = matches!(
                injected,
                Some(played) if played.competition == competition && played.index == index
            );
            let mut result = match injected {
                Some(played) if played.competition == competition && played.index == index => {
                    played.result
                }
                _ => match plans {
                    // El partido propio usa el motor detallado con los planes.
                    Some(plans) if scheduled.involves(self.team) => simulate_match_with_plans(
                        world,
                        scheduled.home,
                        scheduled.away,
                        &rules,
                        match_seed,
                        plans,
                        &[self.team],
                        coach.enabled(CoachMode::Career),
                    )
                    .result(),
                    // El partido de la selección dirigida también es del usuario.
                    Some(plans) if self.national_team.is_some_and(|team| scheduled.involves(team)) => {
                        let national = self.national_team.expect("recién comprobado");
                        simulate_match_with_plans(
                            world,
                            scheduled.home,
                            scheduled.away,
                            &rules,
                            match_seed,
                            plans,
                            &[national],
                            coach.enabled(CoachMode::Career),
                        )
                        .result()
                    }
                    _ => quick_simulate(world, scheduled.home, scheduled.away, &rules, match_seed)
                        .to_result(),
                },
            };
            // Lesiones y sanciones condicionan el marcador simulado del equipo
            // de la carrera; un partido jugado en la ventana se registra tal cual.
            if !from_window {
                self.handicap_for_availability(
                    world,
                    scheduled.home,
                    scheduled.away,
                    &mut result,
                    &mut availability_news,
                );
            }
            if self
                .season_state
                .record_result(competition, index, result)
                .is_err()
            {
                // Serie eliminatoria sin ganador (agregado empatado): se define
                // por penales de forma determinista.
                let (home_penalties, away_penalties) =
                    shootout(match_seed ^ 0x5EED_2017, scheduled.home, scheduled.away);
                result = result.with_penalties(home_penalties, away_penalties);
                self.season_state
                    .record_result(competition, index, result)?;
            }
            self.register_national_match(scheduled.home, scheduled.away, result);
            played.push(CareerMatch {
                round: self.round,
                home: scheduled.home,
                away: scheduled.away,
                home_goals: result.home_goals,
                away_goals: result.away_goals,
            });
        }

        let team_played = played
            .iter()
            .any(|played| played.home == self.team || played.away == self.team);
        self.results.extend(played.iter().copied());
        self.round += 1;
        // La ventana de pases sigue a la jornada: al abrir o cerrar se renuevan
        // (o expiran) las ofertas del mercado.
        self.sync_market_window(world);
        // Primero se descuentan las lesiones/sanciones vigentes y después se
        // sortean las nuevas: una lesión de k partidos hace perder k fechas.
        self.status.tick_match();
        let mut news = availability_news;
        // Las lesiones del partido jugado en la ventana se registran después de
        // descontar las bajas vigentes: la lesión nueva no pierde una fecha en
        // el mismo partido en que ocurrió.
        news.extend(self.register_window_injuries(world, injuries));
        if team_played {
            news.extend(self.roll_squad_events(world, seed));
            let starters = self.register_appearances(world);
            // La semana de trabajo: el cuerpo técnico suma partidos, el
            // enfoque entrena al plantel y el resultado mueve a la dirigencia.
            self.staff.on_match();
            news.extend(self.apply_weekly_training(world, &starters));
            if let Some(own) = played
                .iter()
                .find(|played| played.home == self.team || played.away == self.team)
                .copied()
            {
                self.update_board_confidence(own);
                news.push(format!(
                    "dirigencia: confianza {} ({})",
                    self.board_confidence,
                    board_confidence_label(self.board_confidence)
                ));
            }
        }
        self.last_news = news;
        self.finished = self.season_finished();
        Ok(played)
    }

    /// Ajusta el marcador del equipo de la carrera si tiene jugadores afuera.
    fn handicap_for_availability(
        &self,
        world: &World,
        home: TeamId,
        away: TeamId,
        result: &mut MatchResult,
        news: &mut Vec<String>,
    ) {
        let is_home = if home == self.team {
            true
        } else if away == self.team {
            false
        } else {
            return;
        };
        let squad = world
            .team(self.team)
            .map(|club| club.squad.clone())
            .unwrap_or_default();
        let available = self.status.available_count(&squad);
        let penalty = availability_penalty(available);
        if penalty == 0 {
            return;
        }
        if is_home {
            result.home_goals = result.home_goals.saturating_sub(penalty);
        } else {
            result.away_goals = result.away_goals.saturating_sub(penalty);
        }
        news.push(format!(
            "plantel corto: {available} disponibles · -{penalty} gol(es)"
        ));
    }

    /// Sortea amarillas, rojas y lesiones de la fecha. Determinista.
    fn roll_squad_events(&mut self, world: &World, seed: u64) -> Vec<String> {
        let squad = world
            .team(self.team)
            .map(|club| club.squad.clone())
            .unwrap_or_default();
        let rules = self.rules(world);
        let red_matches = rules
            .red_card_suspension_matches
            .max(DEFAULT_RED_SUSPENSION);
        let mut rng = Rng::from_parts(
            seed ^ self.seed,
            ((self.season as u64) << 20) ^ self.round as u64,
        );
        let mut news = Vec::new();
        for player in squad {
            if !self.status.is_available(player) {
                continue;
            }
            let Some(footballer) = world.player(player) else {
                continue;
            };
            if rng.chance(0.07) {
                if let Some(left) = self.status.book_yellow(player) {
                    news.push(format!(
                        "{} suspendido {} partido(s) por acumulación de amarillas",
                        footballer.name, left
                    ));
                }
            }
            if rng.chance(0.004) {
                let left = self.status.book_red(player, red_matches);
                news.push(format!(
                    "{} expulsado: {} partido(s) de sanción",
                    footballer.name, left
                ));
            }
            let base_risk = if footballer.age >= 32 { 0.022 } else { 0.012 };
            // La recuperación semanal baja el riesgo de lesión.
            let relief = self
                .training_focus
                .map(|focus| focus.effect().injury_relief)
                .unwrap_or(0) as f32
                / 100.0;
            let risk = base_risk * (1.0 - relief);
            if let Some(injury) = Injury::roll(&mut rng, risk) {
                self.status.injuries.insert(player, injury);
                news.push(format!("{} lesionado: {}", footballer.name, injury.label()));
            }
        }
        news
    }

    /// Registra en el parte médico las lesiones del partido jugado en la ventana.
    ///
    /// Sólo toca jugadores del plantel del club del usuario (las de una
    /// selección se descartan) y conserva la peor lesión si ya había una.
    /// Devuelve las noticias para el resumen de la fecha.
    fn register_window_injuries(&mut self, world: &World, injuries: &[MatchInjury]) -> Vec<String> {
        if injuries.is_empty() {
            return Vec::new();
        }
        let squad = self.squad_players(world);
        let mut news = Vec::new();
        for injury in injuries {
            if !squad.contains(&injury.player) {
                continue;
            }
            let fresh = Injury::from_match_injury(injury.severe);
            let kept = match self.status.injury(injury.player) {
                Some(current)
                    if current.matches_out >= fresh.matches_out && current.kind >= fresh.kind =>
                {
                    current
                }
                _ => fresh,
            };
            self.status.injuries.insert(injury.player, kept);
            let name = world
                .player(injury.player)
                .map(|player| player.name.clone())
                .unwrap_or_else(|| format!("#{}", injury.player.0));
            news.push(format!("{name} lesionado en el partido: {}", kept.label()));
        }
        news
    }

    /// Simula todas las fechas restantes. Devuelve cuántos partidos jugó.
    pub fn simulate_rest(&mut self, world: &mut World, seed: u64) -> Result<usize, String> {
        let mut total = 0;
        let mut guard = 0;
        while !self.finished {
            guard += 1;
            if guard > 1_000 {
                return Err("el calendario de la temporada no termina".into());
            }
            let played = self.play_next_round(world, seed.wrapping_add(total as u64))?;
            total += played.len();
        }
        Ok(total)
    }

    // -- entrenamiento, charlas, cuerpo técnico y dirigencia --------------

    /// Cambia el enfoque de entrenamiento semanal (`None` = sin plan).
    pub fn set_training_focus(&mut self, focus: Option<TrainingFocus>) -> Option<TrainingFocus> {
        self.training_focus = focus;
        focus
    }

    /// Pasa al enfoque siguiente (menú) y lo devuelve.
    pub fn cycle_training_focus(&mut self) -> Option<TrainingFocus> {
        let next = self
            .training_focus
            .map(TrainingFocus::next)
            .unwrap_or(crate::career_events::TRAINING_FOCUSES[0]);
        self.training_focus = Some(next);
        Some(next)
    }

    /// Líneas del plan semanal para la UI.
    pub fn training_lines(&self) -> Vec<String> {
        match self.training_focus {
            Some(focus) => vec![focus.line()],
            None => vec!["Sin enfoque semanal: el plantel no entrena entre fechas.".into()],
        }
    }

    // -- entrenamiento individual -----------------------------------------

    /// Asigna un plan individual a un jugador (respeta los cupos).
    pub fn assign_individual_training(
        &mut self,
        player: PlayerId,
        focus: IndividualFocus,
        intensity: TrainingIntensity,
    ) -> Result<(), String> {
        self.individual_training
            .assign(IndividualPlan::new(player, focus, intensity))
    }

    /// Rota el foco del plan de un jugador.
    pub fn cycle_individual_focus(&mut self, player: PlayerId) -> Option<IndividualFocus> {
        self.individual_training
            .plan_mut(player)
            .map(IndividualPlan::cycle_focus)
    }

    /// Rota la intensidad del plan de un jugador.
    pub fn cycle_individual_intensity(&mut self, player: PlayerId) -> Option<TrainingIntensity> {
        self.individual_training
            .plan_mut(player)
            .map(IndividualPlan::cycle_intensity)
    }

    /// Rota el atributo objetivo dentro del foco del plan.
    pub fn cycle_individual_ability(&mut self, player: PlayerId) -> Option<AttributeKind> {
        self.individual_training
            .plan_mut(player)
            .map(IndividualPlan::cycle_ability)
    }

    /// Cancela el plan de un jugador. Devuelve si había uno.
    pub fn cancel_individual_training(&mut self, player: PlayerId) -> bool {
        self.individual_training.cancel(player)
    }

    /// Quita los planes ya completados.
    pub fn clear_completed_individual_training(&mut self) -> usize {
        self.individual_training.clear_completed()
    }

    /// Progreso esperado por semana del plan de un jugador.
    pub fn individual_expected_gain(&self, player: PlayerId) -> Option<u32> {
        let plan = self.individual_training.plan(player)?;
        let played = self.appearances.get(&player).copied().unwrap_or(0) > 0;
        Some(plan.expected_gain(self.staff.development_bonus(), played))
    }

    /// Resumen corto de los planes individuales para la semana de trabajo.
    pub fn individual_training_summary(&self, world: &World) -> Vec<String> {
        let mut lines = vec![format!(
            "Planes individuales: {}/{} cupos",
            self.individual_training.active_count(),
            INDIVIDUAL_TRAINING_SLOTS
        )];
        if self.individual_training.is_empty() {
            lines.push("Sin planes individuales: el plantel sigue el enfoque de equipo.".into());
            return lines;
        }
        for plan in self.individual_training.plans() {
            let name = world
                .player(plan.player)
                .map(|footballer| footballer.name.clone())
                .unwrap_or_else(|| format!("#{}", plan.player.0));
            lines.push(format!(
                "· {name}: {} · {} · {} · {}/{} semanas",
                plan.focus.label(),
                plan.intensity.label(),
                plan.status_label(),
                plan.weeks,
                crate::career_events::INDIVIDUAL_PLAN_WEEKS
            ));
        }
        lines
    }

    /// Pantalla completa de entrenamiento individual: cupos, catálogo y planes.
    pub fn individual_training_lines(&self, world: &World) -> Vec<String> {
        let mut lines = vec![
            format!(
                "Entrenamiento individual · {}/{} cupos",
                self.individual_training.active_count(),
                INDIVIDUAL_TRAINING_SLOTS
            ),
            format!(
                "Focos: {}",
                INDIVIDUAL_FOCUSES
                    .iter()
                    .map(|focus| focus.label())
                    .collect::<Vec<_>>()
                    .join(" · ")
            ),
            format!(
                "Intensidades: {}",
                TRAINING_INTENSITIES
                    .iter()
                    .map(|intensity| format!(
                        "{} (+{} desarrollo, -{} condición)",
                        intensity.label(),
                        intensity.development(),
                        intensity.fatigue()
                    ))
                    .collect::<Vec<_>>()
                    .join(" · ")
            ),
            "El plan se aplica al avanzar la jornada: suma al atributo objetivo, más si el jugador juega minutos y si el cuerpo técnico acompaña."
                .into(),
        ];
        if self.individual_training.is_empty() {
            lines.push(
                "Sin planes individuales: asigná uno con «Asignar plan a jugador».".into(),
            );
            return lines;
        }
        let staff_bonus = self.staff.development_bonus();
        for plan in self.individual_training.plans() {
            let name = world
                .player(plan.player)
                .map(|footballer| footballer.name.clone())
                .unwrap_or_else(|| format!("#{}", plan.player.0));
            let played = self.appearances.get(&plan.player).copied().unwrap_or(0) > 0;
            lines.push(plan.line(&name, staff_bonus, played));
        }
        lines
    }

    /// Último resultado del equipo propio en la carrera (liga o copa).
    pub fn last_result(&self) -> Option<CareerMatch> {
        self.results
            .iter()
            .rev()
            .find(|played| played.home == self.team || played.away == self.team)
            .copied()
    }

    /// Goles a favor y en contra del último partido propio.
    pub fn last_score(&self) -> Option<(u8, u8)> {
        let played = self.last_result()?;
        if played.home == self.team {
            Some((played.home_goals, played.away_goals))
        } else {
            Some((played.away_goals, played.home_goals))
        }
    }

    /// Ánimo del equipo para la charla: sale del último resultado.
    pub fn match_mood(&self) -> MatchMood {
        self.last_score()
            .map(|(for_goals, against)| MatchMood::from_goals(for_goals, against))
            .unwrap_or_else(MatchMood::default_for_empty)
    }

    /// Da la charla de la jornada (una sola por jornada).
    ///
    /// Aplica el efecto determinista de [`talk_effect`] a la forma de cada
    /// jugador del plantel, a la moral de la carrera y a la confianza de la
    /// dirigencia; el liderazgo del cuerpo técnico suma a la moral.
    pub fn hold_talk(
        &mut self,
        world: &mut World,
        tone: TeamTalkTone,
        venue: TalkVenue,
    ) -> Result<TalkOutcome, String> {
        if self.last_talk_round == Some(self.round) {
            return Err("ya diste la charla de esta jornada".into());
        }
        let mood = self.match_mood();
        let mut effect = talk_effect(tone, mood, venue);
        effect.morale =
            (effect.morale as i16 + self.staff.talk_bonus() as i16).clamp(-10, 10) as i8;
        self.morale = (self.morale + effect.morale as i16).clamp(-10, 10);
        self.board_confidence = adjust_board_confidence(
            self.board_confidence,
            effect.board as i16 + (self.staff.board_bonus() / 2) as i16,
        );
        for player in self.squad_players(world) {
            if let Some(footballer) = world.player_mut(player) {
                footballer.form = (footballer.form as i16 + effect.form as i16).clamp(-5, 5) as i8;
            }
        }
        let text = talk_text(tone, mood, venue, effect, self.morale);
        let outcome = TalkOutcome {
            tone,
            venue,
            mood,
            effect,
            text,
        };
        self.last_talk = Some(outcome.clone());
        self.last_talk_round = Some(self.round);
        Ok(outcome)
    }

    /// Etiqueta cualitativa de la confianza de la dirigencia.
    pub fn board_confidence_label(&self) -> &'static str {
        board_confidence_label(self.board_confidence)
    }

    /// Líneas del proyecto: confianza, moral, condición y contrato.
    pub fn project_lines(&self, world: &World) -> Vec<String> {
        let squad = self.squad_players(world);
        let mut condition_total = 0u32;
        let mut form_total = 0i32;
        let mut count = 0u32;
        for player in &squad {
            if let Some(footballer) = world.player(*player) {
                condition_total += footballer.condition as u32;
                form_total += footballer.form as i32;
                count += 1;
            }
        }
        // Sin jugadores (count == 0) los totales quedan en 0, que es lo mismo
        // que devuelve checked_div: idéntico a la guarda que había antes.
        let (condition, form) = (
            condition_total.checked_div(count).unwrap_or(0) as u8,
            form_total.checked_div(count as i32).unwrap_or(0) as i8,
        );
        let mut lines = vec![
            format!(
                "Dirigencia: confianza {} ({})",
                self.board_confidence,
                self.board_confidence_label()
            ),
            format!(
                "Moral del plantel: {:+} · condición media {} · forma media {:+}",
                self.morale, condition, form
            ),
            format!(
                "Reputación {} · sueldo {} · contrato {} año(s)",
                self.reputation, self.manager_wage, self.manager_years
            ),
        ];
        if let Some(national) = self.national_team {
            lines.push(format!(
                "Selección: {}",
                crate::text::team_name(world, national)
            ));
        }
        lines
    }

    /// Líneas del cuerpo técnico y sus aportes.
    pub fn staff_lines(&self) -> Vec<String> {
        vec![
            self.staff.summary(),
            format!(
                "Aportes: desarrollo +{} · charla {:+} · dirigencia {:+}",
                self.staff.development_bonus(),
                self.staff.talk_bonus(),
                self.staff.board_bonus()
            ),
        ]
    }

    /// Líneas de selecciones: la que dirigís y las ofertas pendientes.
    pub fn national_offer_lines(&self, world: &World) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(national) = self.national_team {
            lines.push(format!(
                "Dirigís la selección de {}",
                crate::text::team_name(world, national)
            ));
        }
        if self.national_offers.is_empty() {
            lines.push("Selecciones: sin ofertas (hace falta reputación y logros).".into());
        } else {
            lines.push("Ofertas para dirigir selecciones:".into());
            for offer in &self.national_offers {
                lines.push(format!("· {}", offer.label()));
            }
        }
        lines
    }

    /// Recalcula las ofertas de selección con el estado actual.
    ///
    /// Se llama en la pretemporada; si ya dirigís una selección no hay
    /// ofertas nuevas. Devuelve cuántas quedaron.
    pub fn refresh_national_offers(&mut self, world: &World) -> usize {
        self.national_offers = if self.national_team.is_some() {
            Vec::new()
        } else {
            generate_national_offers(
                world,
                self.reputation,
                self.trophies.len(),
                self.history.len(),
                self.seed ^ 0x5E1E_C7E0,
            )
        };
        self.national_offers.len()
    }

    /// Acepta una oferta de selección (solo en pretemporada).
    ///
    /// La carrera sigue en el club: la selección se dirige en paralelo, como
    /// permiten los juegos de gestión. Suma la mitad del sueldo de la
    /// selección al contrato del técnico, reputación y confianza, y genera la
    /// primera convocatoria (balanceada por puesto) para que se pueda jugar la
    /// próxima ventana internacional.
    pub fn accept_national_offer(
        &mut self,
        world: &mut World,
        index: usize,
    ) -> Result<String, String> {
        if self.round != 0 || !self.results.is_empty() {
            return Err("solo se puede aceptar en la pretemporada".into());
        }
        if self.national_team.is_some() {
            return Err("ya dirigís una selección".into());
        }
        let offer = self
            .national_offers
            .get(index)
            .cloned()
            .ok_or("oferta de selección inexistente")?;
        self.national_team = Some(offer.team);
        // Convocatoria inicial: la mejor balanceada por línea. El usuario la
        // edita después desde la pantalla de selección.
        let called = national::auto_callup(world, offer.team).unwrap_or(0);
        // El calendario de la pretemporada se rearma con ventanas
        // internacionales para que los partidos de selección no se crucen con
        // los de clubes (todavía no se jugó ninguna fecha).
        self.refresh_calendar_for_national(world)?;
        self.manager_wage = self.manager_wage.saturating_add(offer.wage / 2);
        self.reputation = self.reputation.saturating_add(2).min(99);
        self.board_confidence = adjust_board_confidence(self.board_confidence, 5);
        self.national_offers.clear();
        Ok(format!(
            "dirigís la selección de {} · sueldo extra {} · {} convocados",
            offer.country,
            offer.wage / 2,
            called
        ))
    }

    /// Descarta las ofertas de selección.
    pub fn decline_national_offers(&mut self) {
        self.national_offers.clear();
    }

    /// Rearma el calendario de la temporada en curso con ventanas
    /// internacionales si dirigís una selección.
    ///
    /// Sólo vale en pretemporada (sin fechas jugadas): los partidos de clubes
    /// se corren fuera de las ventanas y los de selecciones se agrupan ahí,
    /// así un convocado no juega dos partidos el mismo día.
    pub fn refresh_calendar_for_national(&mut self, world: &World) -> Result<(), String> {
        if self.round != 0 || !self.results.is_empty() {
            return Err("sólo se puede rearmar el calendario en la pretemporada".into());
        }
        let config = SeasonConfig {
            start: self.season_state.config.start,
            international_windows: if self.national_team.is_some() {
                national::international_windows(self.season)
            } else {
                Vec::new()
            },
            ..self.season_state.config.clone()
        };
        self.season_state = Season::from_world(world, self.season, config)?;
        Ok(())
    }

    /// Texto de la pantalla de la semana de trabajo.
    pub fn week_lines(&self, world: &World) -> Vec<String> {
        let mut lines = vec!["Entrenamiento semanal".to_string()];
        lines.extend(self.training_lines());
        lines.push(String::new());
        lines.push("Entrenamiento individual".into());
        lines.extend(self.individual_training_summary(world));
        lines.push(String::new());
        lines.push("Charla de la jornada".into());
        match &self.last_talk {
            Some(talk) => lines.push(talk.text.clone()),
            None => lines.push("Todavía no hablaste con el plantel.".into()),
        }
        lines.push(format!(
            "Opciones: {}",
            crate::career_events::TEAM_TALK_TONES
                .iter()
                .map(|tone| tone.label())
                .collect::<Vec<_>>()
                .join(" · ")
        ));
        lines.push(String::new());
        lines.push("Cuerpo técnico".into());
        lines.extend(self.staff_lines());
        lines.push(String::new());
        lines.extend(self.project_lines(world));
        lines.push(String::new());
        lines.extend(self.national_offer_lines(world));
        if self.national_team.is_some() {
            lines.push(String::new());
            lines.extend(self.national_summary_lines(world));
        }
        lines
    }

    /// Aplica una semana de entrenamiento al plantel (condición, forma y
    /// desarrollo) según el enfoque elegido.
    ///
    /// Determinista: la misma carrera con el mismo enfoque produce
    /// exactamente el mismo desarrollo. Los cupos de desarrollo salen del
    /// enfoque, del cuerpo técnico y de la moral, y se reparten entre los
    /// jugadores de hasta 25 años que no llegaron a su techo de potencial.
    fn apply_weekly_training(&mut self, world: &mut World, starters: &[PlayerId]) -> Vec<String> {
        let mut news = Vec::new();
        let squad = self.squad_players(world);
        self.individual_training.retain_players(&squad);
        if let Some(focus) = self.training_focus {
            let effect = focus.effect();
            for player in &squad {
                if let Some(footballer) = world.player_mut(*player) {
                    footballer.condition =
                        (footballer.condition as i16 + effect.condition as i16).clamp(1, 100) as u8;
                    footballer.form =
                        (footballer.form as i16 + (effect.morale / 2) as i16).clamp(-5, 5) as i8;
                }
            }
            let slots = (effect.development
                + effect.youth
                + self.staff.development_bonus() as i8
                + (self.morale / 4) as i8)
                .max(0) as usize;
            if slots > 0 {
                let mut rng = Rng::from_parts(
                    self.seed ^ 0x7A41_2017,
                    ((self.season as u64) << 32) ^ (self.round as u64),
                );
                let mut candidates = developable_players(world, &squad);
                rng.shuffle(&mut candidates);
                let attributes = focus.attributes();
                for player in candidates.into_iter().take(slots) {
                    let potential = self.lifecycle.potential(player).unwrap_or(99);
                    let Some(footballer) = world.player_mut(player) else {
                        continue;
                    };
                    if footballer.overall() >= potential {
                        continue;
                    }
                    let attribute = attributes[rng.range_usize(0, attributes.len() - 1)];
                    let current = attribute.get(&footballer.attributes);
                    if current < 99 {
                        attribute.set(&mut footballer.attributes, current + 1);
                    }
                }
            }
        }
        // Planes individuales: cada uno desarrolla su atributo objetivo y cansa
        // según la intensidad; los cupos ya están limitados al asignarlos.
        let plans: Vec<IndividualPlan> = self.individual_training.active_plans().cloned().collect();
        let staff_bonus = self.staff.development_bonus();
        for plan in plans {
            let player = plan.player;
            let played = starters.contains(&player);
            let gain = individual_gain(plan.intensity, staff_bonus, played);
            let fatigue = plan.intensity.fatigue() as i16;
            let potential = self.lifecycle.potential(player).unwrap_or(99);
            if let Some(footballer) = world.player_mut(player) {
                footballer.condition =
                    (footballer.condition as i16 - fatigue).clamp(1, 100) as u8;
                if footballer.overall() < potential {
                    let mut order: Vec<AttributeKind> = vec![plan.ability];
                    order.extend(
                        plan.focus
                            .attributes()
                            .iter()
                            .copied()
                            .filter(|attribute| *attribute != plan.ability),
                    );
                    let mut remaining = gain;
                    for attribute in order {
                        if remaining == 0 {
                            break;
                        }
                        let current = attribute.get(&footballer.attributes);
                        if current < 99 {
                            attribute.set(&mut footballer.attributes, current + 1);
                            remaining -= 1;
                        }
                    }
                }
            }
            let risk = individual_injury_risk(plan.intensity, staff_bonus);
            if risk > 0.0 && self.status.injury(player).is_none() {
                let mut rng = Rng::from_parts(
                    self.seed ^ 0x7EA1_2017,
                    (((self.season as u64) << 32) ^ ((self.round as u64) << 16)) ^ player.0 as u64,
                );
                if let Some(injury) = Injury::roll(&mut rng, risk) {
                    self.status.injuries.insert(player, injury);
                    let name = world
                        .player(player)
                        .map(|footballer| footballer.name.clone())
                        .unwrap_or_default();
                    news.push(format!("{name} lesionado en el plan individual: {}", injury.label()));
                }
            }
            if let Some(entry) = self.individual_training.plan_mut(player) {
                entry.progress += gain;
                entry.weeks = entry.weeks.saturating_add(1);
                if entry.is_complete() {
                    let name = world
                        .player(player)
                        .map(|footballer| footballer.name.clone())
                        .unwrap_or_default();
                    news.push(format!(
                        "{name} completó su plan individual de {}",
                        entry.focus.label()
                    ));
                }
            }
        }
        news
    }

    /// Mueve la confianza de la dirigencia con el resultado del partido.
    fn update_board_confidence(&mut self, own: CareerMatch) {
        let (for_goals, against) = if own.home == self.team {
            (own.home_goals, own.away_goals)
        } else {
            (own.away_goals, own.home_goals)
        };
        self.board_confidence = adjust_board_confidence(
            self.board_confidence,
            board_confidence_for_result(for_goals, against),
        );
    }

    /// Cierra la temporada y arranca la siguiente.
    ///
    /// Aplica ascensos/descensos, premios de la dirigencia, presupuesto y
    /// reputación, y arma el calendario del año siguiente con `rb-comp`.
    pub fn next_season(&mut self, world: &mut World) -> Result<(), String> {
        if !self.finished {
            return Err("hay que terminar la temporada actual primero".into());
        }
        // Primero vuelven los cedidos: así el vencimiento de contratos y el
        // mínimo de plantel se calculan con el plantel real.
        let loan_news = self.return_loans(world);
        let report = self.season_state.finish()?;
        let league_index = self
            .season_state
            .competition_index(self.competition)
            .ok_or("la liga de la carrera no está en la temporada")?;
        let league = &self.season_state.competitions[league_index];
        let table = league
            .tables
            .first()
            .ok_or("la liga no tiene tabla de posiciones")?;
        let sorted = table.sorted();
        let champion = sorted
            .first()
            .map(|entry| entry.team)
            .ok_or("la tabla de la liga está vacía")?;
        let position = table.position_of(self.team).unwrap_or(sorted.len());
        let (points, played) = sorted
            .iter()
            .find(|entry| entry.team == self.team)
            .map(|entry| (entry.points, entry.played))
            .unwrap_or((0, 0));
        let cup_champion = self.cup.and_then(|cup| self.season_state.champion(cup));
        let cup_won = cup_champion == Some(self.team);
        let promoted = report.promoted.contains(&self.team);
        let relegated = report.relegated.contains(&self.team);
        let cup_qualified = report.cup_qualifiers.contains(&self.team);

        // Premios individuales de la liga antes de resetear la temporada.
        let awards = league_awards(world, table, self.season);

        // Títulos del club en la temporada (liga, copa, supercopa...).
        for winner in &report.champions {
            if winner.team != self.team {
                continue;
            }
            let name = world
                .competition(winner.competition)
                .map(|competition| competition.name.clone())
                .unwrap_or_else(|| "Título".into());
            self.trophies.push(CareerTrophy {
                season: self.season,
                competition: winner.competition,
                name,
            });
        }

        self.history.push(CareerSeasonSummary {
            season: self.season,
            position,
            champion,
            cup_champion,
            points,
            played,
            awards,
        });

        // Objetivos, premios y reputación.
        let met: Vec<bool> = self
            .objectives
            .iter()
            .map(|objective| evaluate_objective(*objective, position, relegated, cup_won))
            .collect();
        let met_count = met.iter().filter(|value| **value).count();
        let award = board_award(
            position,
            sorted.len(),
            met_count,
            self.objectives.len(),
            cup_won,
            promoted,
            relegated,
        );
        let board_message = board_reaction(
            met_count,
            self.objectives.len(),
            position,
            sorted.len(),
            cup_won,
            relegated,
            &award,
        );
        let wage_bill = self.wage_bill();
        let season_income = self.season_income();
        let review = BoardReview {
            season: self.season,
            position,
            champion,
            cup_champion,
            objectives: self.objectives.clone(),
            met,
            promoted,
            relegated,
            cup_qualified,
            budget_award: award.budget,
            reputation_change: award.reputation,
            wage_bill,
            season_income,
            board_message,
        };
        // Cierre económico: ingresos - sueldos + premio de la dirigencia.
        if let Some(club) = world.team_mut(self.team) {
            club.budget = club
                .budget
                .saturating_add(season_income)
                .saturating_sub(wage_bill)
                .saturating_add(award.budget);
        }
        self.reputation = (self.reputation as i16 + award.reputation as i16).clamp(1, 99) as u8;
        if let Some(club) = world.team_mut(self.team) {
            club.reputation = self.reputation;
        }
        self.qualified_for_cup = cup_qualified;
        self.reviews.push(review);
        // La confianza de la dirigencia acompaña la evaluación del proyecto:
        // objetivos cumplidos, ascenso o copa la suben; descenso la hunde.
        self.board_confidence = adjust_board_confidence(
            self.board_confidence,
            board_confidence_for_review(
                met_count,
                self.objectives.len(),
                promoted,
                relegated,
                cup_won,
            ) + self.staff.board_bonus() as i16,
        );

        // Contabilidad de la temporada y movimientos del resto del mercado.
        self.market.ledger.wages = wage_bill;
        self.market.ledger.season_income = season_income;
        self.market.ledger.prize = award.budget;
        let mut ai_news = ai_transfer_round(
            world,
            self.team,
            self.seed ^ self.season as u64,
            MAX_AI_DEALS,
        );
        // Mercado de agentes libres: los clubes de IA sueltan excedentes y
        // veteranos y después fichan lo que necesitan, sin tocar tu equipo.
        ai_news.extend(ai_release_surplus(
            world,
            self.team,
            self.seed ^ (self.season as u64) ^ 0x5E1E_2017,
        ));
        ai_news.extend(ai_free_agent_round(
            world,
            self.team,
            self.seed ^ (self.season as u64) ^ 0xF4EE_2017,
        ));

        // Contratos: pasa una temporada. Los que vencen se van si el plantel
        // tiene margen; si no, la dirigencia renueva para no romper el mínimo.
        let expired = self.contracts.tick_season();
        let mut squad_size = self.squad_size(world);
        let mut news = loan_news;
        for player in expired {
            let squad = self.squad_players(world);
            if !squad.contains(&player) {
                continue;
            }
            if squad_size <= CAREER_MIN_SQUAD {
                if let Some(footballer) = world.player(player) {
                    let wage = renewal_wage(footballer, 1);
                    let name = footballer.name.clone();
                    self.contracts.set(player, Contract::new(1, wage));
                    news.push(format!("{name}: renovación automática por 1 año"));
                }
            } else {
                let name = world
                    .player(player)
                    .map(|footballer| footballer.name.clone())
                    .unwrap_or_default();
                if world.transfer_player(player, None).is_ok() {
                    squad_size -= 1;
                    news.push(format!("{name} quedó libre al vencer su contrato"));
                }
            }
        }
        self.status.clear_season();
        self.status.retain_players(&self.squad_players(world));

        // Ciclo de vida de los planteles: edad, desarrollo, retiros y cantera.
        // Se corre con la temporada vieja todavía cargada para conservar los
        // partidos jugados (minutos) y las reglas de la liga.
        let rounds = self.total_rounds().max(1);
        // La cantera respeta el tope de plantel de la liga y el mínimo de la
        // carrera, no los valores por defecto del módulo de ciclo de vida.
        let squad_limit = self.max_squad(world) as u16;
        let mut lifecycle_config = self.lifecycle.config();
        lifecycle_config.min_squad = CAREER_MIN_SQUAD as u8;
        lifecycle_config.max_squad = squad_limit;
        self.lifecycle.set_config(lifecycle_config);
        let lifecycle_seed = self
            .seed
            ^ (self.season as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let lifecycle = self.lifecycle.advance_season(
            world,
            self.season,
            &self.appearances,
            rounds,
            lifecycle_seed,
        );
        self.last_intake = lifecycle.intake_for(self.team).cloned();
        self.last_retirements = lifecycle
            .retired
            .iter()
            .filter(|record| record.team == Some(self.team))
            .cloned()
            .collect();
        news.extend(lifecycle.news_for(self.team));
        // Los juveniles promovidos firman su primer contrato.
        let squad = self.squad_players(world);
        for player in &squad {
            if self.contracts.get(*player).is_some() {
                continue;
            }
            if let Some(footballer) = world.player(*player) {
                let wage = player_wage(footballer);
                self.contracts
                    .set(*player, Contract::new(CAREER_SIGNING_YEARS, wage));
            }
        }
        self.contracts.retain_players(&squad);
        self.status.retain_players(&squad);

        // Contrato del técnico: si vence, la dirigencia lo renueva un año.
        self.manager_years = self.manager_years.saturating_sub(1);
        if self.manager_years == 0 {
            self.manager_years = 1;
            news.push("la dirigencia renovó tu contrato por un año".into());
        }
        self.last_news = news;

        // Ascensos y descensos sobre las competiciones del mundo.
        apply_division_changes(world, &report);
        // Selecciones: guarda la edición del ciclo jugada y suma los títulos
        // internacionales al palmarés de selección (separado del club).
        let national_titles_before = self.national_trophies.len();
        self.register_national_trophies(world, &report);
        if self.national_trophies.len() > national_titles_before {
            // Ganar un torneo internacional también suma prestigio.
            self.reputation = (self.reputation as i16 + 5).clamp(1, 99) as u8;
        }
        apply_international_changes(world, &report);
        // Convocatorias de la IA para las selecciones sin lista. Las que ya
        // tienen convocatoria (la del usuario incluida) no se tocan.
        national::ensure_ai_callups(world);

        // Nueva temporada: mismo motor, calendario nuevo.
        self.season += 1;
        world.meta.season = self.season;
        self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.competition = world
            .competitions
            .values()
            .find(|competition| competition.is_league() && competition.teams.contains(&self.team))
            .map(|competition| competition.id)
            .ok_or("tu equipo quedó fuera de toda liga")?;
        self.cup = world
            .competitions
            .values()
            .find(|competition| competition.kind == CompetitionKind::Cup)
            .map(|competition| competition.id);

        // Ofertas de trabajo para la pretemporada (se pueden aceptar antes de
        // jugar la primera fecha) y ofertas de selecciones según reputación.
        self.job_offers = self.generate_job_offers(world, position, met_count);
        self.refresh_national_offers(world);
        self.last_talk_round = None;
        // La moral se enfría entre temporadas.
        self.morale /= 2;

        let config = SeasonConfig {
            start: GameDate::new(self.season, 7, 1),
            // Con una selección dirigida se reservan ventanas internacionales.
            international_windows: if self.national_team.is_some() {
                national::international_windows(self.season)
            } else {
                Vec::new()
            },
            ..self.season_state.config.clone()
        };
        self.season_state = Season::from_world(world, self.season, config)?;
        self.round = 0;
        self.results.clear();
        self.finished = false;
        self.objectives = board_objectives(world, self.team, self.competition);
        self.appearances.clear();
        self.individual_training
            .retain_players(&self.squad_players(world));
        self.individual_training.clear_completed();

        // Mercado nuevo: pretemporada con ofertas frescas y noticias del resto.
        self.market.window = TransferWindow::for_round(0, 0);
        self.market.pending_transfers.clear();
        self.market.pending_renewals.clear();
        self.market.incoming = generate_incoming_offers(
            world,
            self.team,
            &self.contracts,
            self.seed,
            self.season,
            0,
            MAX_INCOMING_OFFERS,
        );
        for line in ai_news {
            self.market.push_news(line);
        }
        self.market.push_news(format!(
            "temporada {}: mercado de pretemporada abierto",
            self.season
        ));
        Ok(())
    }

    /// Ofertas de trabajo deterministas para la pretemporada.
    ///
    /// Un técnico con buena temporada y reputación recibe ofertas de clubes
    /// más prestigiosos; si la temporada fue mala no hay ofertas y sigue en su
    /// club. El orden es por prestigio y el desempate por id.
    fn generate_job_offers(
        &self,
        world: &World,
        position: usize,
        met_count: usize,
    ) -> Vec<JobOffer> {
        let team_count = world
            .competition(self.competition)
            .map(|competition| competition.teams.len())
            .unwrap_or(1)
            .max(1);
        let position_bonus = (team_count + 1 - position.clamp(1, team_count)) as i32;
        let standing = self.reputation as i32 + met_count as i32 * 6 + position_bonus * 2;
        if standing < 40 {
            return Vec::new();
        }
        let mut offers: Vec<JobOffer> = Vec::new();
        for competition in world.competitions.values() {
            if !competition.is_league() {
                continue;
            }
            for club in &competition.teams {
                if *club == self.team {
                    continue;
                }
                let prestige = world.team(*club).map(|team| team.reputation).unwrap_or(0);
                // Un club solo te busca si tu nivel alcanza para su prestigio.
                if prestige as i32 > standing + 10 {
                    continue;
                }
                let mut rng = Rng::from_parts(
                    self.seed ^ (self.season as u64),
                    club.0 as u64 ^ 0x10B5_2017,
                );
                let wage = 150 + prestige as u32 * 5 + met_count as u32 * 20;
                let years = rng.range_u32(2, 3) as u8;
                offers.push(JobOffer {
                    club: *club,
                    competition: competition.id,
                    wage,
                    years,
                    prestige,
                });
            }
        }
        offers.sort_by_key(|offer| (std::cmp::Reverse(offer.quality()), offer.club.0));
        offers.dedup_by_key(|offer| offer.club);
        offers.truncate(CAREER_JOB_OFFER_LIMIT);
        offers
    }

    // -- presupuesto y plantel -------------------------------------------

    pub fn budget(&self, world: &World) -> u32 {
        world.team(self.team).map(|club| club.budget).unwrap_or(0)
    }

    pub fn squad_size(&self, world: &World) -> usize {
        world
            .team(self.team)
            .map(|club| club.squad.len())
            .unwrap_or(0)
    }

    /// Tope de plantel según las reglas de la liga.
    pub fn max_squad(&self, world: &World) -> usize {
        self.rules(world).max_squad.max(CAREER_MIN_SQUAD as u16) as usize
    }

    /// Jugadores del plantel, en el orden en que los guarda el club.
    pub fn squad_players(&self, world: &World) -> Vec<PlayerId> {
        world
            .team(self.team)
            .map(|club| club.squad.clone())
            .unwrap_or_default()
    }

    // -- contratos y sueldos ---------------------------------------------

    pub fn contract_of(&self, player: PlayerId) -> Option<Contract> {
        self.contracts.get(player)
    }

    /// Sueldo del plantel por temporada (se descuenta al cerrarla).
    pub fn wage_bill(&self) -> u32 {
        self.contracts.wage_bill()
    }

    /// Ingresos de la temporada: taquilla/TV según reputación.
    pub fn season_income(&self) -> u32 {
        CAREER_BASE_INCOME + self.reputation as u32 * CAREER_INCOME_PER_REPUTATION
    }

    /// Contratos que vencen al terminar la temporada, ordenados por sueldo.
    pub fn expiring_contracts(&self, world: &World) -> Vec<PlayerId> {
        let squad = self.squad_players(world);
        let mut players: Vec<PlayerId> = squad
            .into_iter()
            .filter(|player| {
                self.contracts
                    .get(*player)
                    .map(|contract| contract.years <= 1)
                    .unwrap_or(true)
            })
            .collect();
        players.sort_by_key(|player| {
            std::cmp::Reverse(
                self.contracts
                    .get(*player)
                    .map(|contract| contract.wage)
                    .unwrap_or(0),
            )
        });
        players
    }

    /// Renueva el contrato de un jugador del plantel.
    ///
    /// Decisión: la renovación no tiene costo de fichaje, pero paga una prima
    /// equivalente a medio sueldo anual del nuevo contrato, descontada del
    /// presupuesto. El sueldo nuevo sale de [`renewal_wage`].
    pub fn renew_contract(
        &mut self,
        world: &mut World,
        player: PlayerId,
    ) -> Result<String, String> {
        let club = world.team(self.team).ok_or("tu club no existe")?;
        if !club.squad.contains(&player) {
            return Err("ese jugador no está en tu plantel".into());
        }
        let footballer = world.player(player).ok_or("jugador inexistente")?.clone();
        let years = CAREER_RENEWAL_YEARS;
        let wage = renewal_wage(&footballer, years);
        let bonus = wage / 2;
        let budget = club.budget;
        if budget < bonus {
            return Err(format!(
                "presupuesto insuficiente para la prima: cuesta {bonus} y tenés {budget}"
            ));
        }
        self.contracts.set(player, Contract::new(years, wage));
        if let Some(club) = world.team_mut(self.team) {
            club.budget = club.budget.saturating_sub(bonus);
        }
        Ok(format!(
            "{} renovado por {years} años · sueldo {wage} · prima {bonus}",
            footballer.name
        ))
    }

    /// Renueva al técnico por dos temporadas con aumento.
    pub fn renew_manager_contract(&mut self) -> Result<String, String> {
        if self.manager_years > 1 {
            return Err(format!(
                "todavía te quedan {} años de contrato",
                self.manager_years
            ));
        }
        self.manager_years = 2;
        self.manager_wage = self.manager_wage.saturating_add(50);
        Ok(format!(
            "contrato renovado: 2 años · sueldo {}",
            self.manager_wage
        ))
    }

    // -- ofertas de trabajo ----------------------------------------------

    /// Acepta una oferta de otro club en la pretemporada.
    ///
    /// Cambia de club, rearma el calendario con el nuevo equipo y reinicia el
    /// plantel contratado. El historial y la reputación se conservan.
    pub fn accept_job_offer(&mut self, world: &mut World, index: usize) -> Result<String, String> {
        if self.round != 0 || !self.results.is_empty() {
            return Err("solo se puede cambiar de club en la pretemporada".into());
        }
        let offer = *self
            .job_offers
            .get(index)
            .ok_or("oferta de trabajo inexistente")?;
        if world.team(offer.club).is_none() {
            return Err("el club de la oferta ya no existe".into());
        }
        self.team = offer.club;
        self.competition = offer.competition;
        self.manager_years = offer.years;
        self.manager_wage = offer.wage;
        // El cuerpo técnico cambia de club: cae su familiaridad.
        let lost_familiarity = self.staff.change_club(offer.club);
        self.last_talk_round = None;
        self.contracts = initial_contracts(world, self.team, self.seed ^ offer.club.0 as u64);
        self.appearances.clear();
        self.market.pending_transfers.clear();
        self.market.pending_renewals.clear();
        self.market.window = TransferWindow::for_round(0, 0);
        self.market.incoming = generate_incoming_offers(
            world,
            self.team,
            &self.contracts,
            self.seed ^ offer.club.0 as u64,
            self.season,
            0,
            MAX_INCOMING_OFFERS,
        );
        self.status.clear_season();
        self.job_offers.clear();
        self.objectives = board_objectives(world, self.team, self.competition);
        let config = self.season_state.config.clone();
        self.season_state = Season::from_world(world, self.season, config)?;
        Ok(format!(
            "fichado como técnico de {} · sueldo {} · familiaridad del cuerpo técnico -{}",
            crate::text::team_name(world, self.team),
            self.manager_wage,
            lost_familiarity
        ))
    }

    /// Descarta las ofertas de trabajo y sigue en el club.
    pub fn decline_job_offers(&mut self) {
        self.job_offers.clear();
    }

    // -- historial, palmarés y récords ------------------------------------

    pub fn trophies(&self) -> &[CareerTrophy] {
        &self.trophies
    }

    /// Récords históricos, recalculados del historial (nunca se desactualizan).
    pub fn records(&self) -> CareerRecords {
        let mut records = CareerRecords {
            titles: self.trophies.len(),
            ..CareerRecords::default()
        };
        for summary in &self.history {
            if records
                .best_position
                .map(|(_, position)| summary.position < position)
                .unwrap_or(true)
            {
                records.best_position = Some((summary.season, summary.position));
            }
            if records
                .most_points
                .map(|(_, points)| summary.points > points)
                .unwrap_or(true)
            {
                records.most_points = Some((summary.season, summary.points));
            }
            if let Some(scorer) = summary.awards.top_scorer {
                let better = records
                    .top_scorer
                    .map(|(player, goals, _)| {
                        scorer.goals > goals
                            || (scorer.goals == goals && scorer.player.0 < player.0)
                    })
                    .unwrap_or(true);
                if better {
                    records.top_scorer = Some((scorer.player, scorer.goals, summary.season));
                }
            }
        }
        records
    }

    /// Líneas de palmarés: títulos del club y campeones por temporada.
    pub fn palmares_lines(&self, world: &World) -> Vec<String> {
        let mut lines = vec![format!(
            "Títulos del club en la carrera: {} · temporadas dirigidas: {}",
            self.trophies.len(),
            self.history.len()
        )];
        if self.trophies.is_empty() {
            lines.push("Todavía no ganaste ningún título.".into());
        } else {
            for trophy in self.trophies.iter().rev().take(8) {
                lines.push(format!("· {}", trophy.label()));
            }
        }
        for summary in self.history.iter().rev().take(8) {
            lines.push(format!(
                "· T{}: {}º · {} pts · liga {} · copa {}",
                summary.season,
                summary.position,
                summary.points,
                crate::text::team_short(world, summary.champion),
                summary
                    .cup_champion
                    .map(|team| crate::text::team_short(world, team))
                    .unwrap_or_else(|| "s/d".into())
            ));
        }
        // Palmarés de selección: separado del club.
        if !self.national_trophies.is_empty() || !self.national_records.is_empty() {
            lines.push(String::new());
            lines.push(format!(
                "Selección: {} títulos · {} temporadas dirigidas",
                self.national_trophies.len(),
                self.national_records.len()
            ));
            for trophy in self.national_trophies.iter().rev().take(6) {
                lines.push(format!("· {}", trophy.label()));
            }
            for record in self.national_records.iter().rev().take(6) {
                lines.push(format!("· {}", record.label()));
            }
        }
        lines
    }

    /// Líneas de récords históricos.
    pub fn records_lines(&self, world: &World) -> Vec<String> {
        let records = self.records();
        let mut lines = vec![format!("Títulos como técnico: {}", records.titles)];
        match records.best_position {
            Some((season, position)) => {
                lines.push(format!("Mejor puesto: {position}º en T{season}"))
            }
            None => lines.push("Mejor puesto: sin temporadas cerradas".into()),
        }
        match records.most_points {
            Some((season, points)) => {
                lines.push(format!("Máxima puntuación: {points} pts en T{season}"))
            }
            None => lines.push("Máxima puntuación: sin temporadas cerradas".into()),
        }
        match records.top_scorer {
            Some((player, goals, season)) => lines.push(format!(
                "Máximo goleador de la carrera: {} · {goals} goles en T{season}",
                world
                    .player(player)
                    .map(|footballer| footballer.name.clone())
                    .unwrap_or_else(|| format!("jugador {}", player.0))
            )),
            None => lines.push("Máximo goleador de la carrera: sin datos".into()),
        }
        lines
    }

    /// Lesionados y sancionados del plantel, con el motivo.
    pub fn unavailable_players(&self, world: &World) -> Vec<(PlayerId, String)> {
        self.status.unavailable(&self.squad_players(world))
    }

    // -- mercado de pases -------------------------------------------------

    /// Agentes libres ordenados por nivel (los mejores primero).
    pub fn free_agents(&self, world: &World) -> Vec<PlayerId> {
        let mut agents: Vec<&Player> = world
            .players
            .values()
            .filter(|player| player.team.is_none())
            .collect();
        agents.sort_by(|a, b| b.overall().cmp(&a.overall()).then(a.id.cmp(&b.id)));
        agents.into_iter().map(|player| player.id).collect()
    }

    /// Mercado completo: primero los agentes libres y después los jugadores de
    /// otros clubes que valga la pena fichar (hasta [`CAREER_MARKET_LIMIT`]).
    pub fn market_entries(&self, world: &World) -> Vec<MarketEntry> {
        let mut entries: Vec<MarketEntry> = world
            .players
            .values()
            .filter(|player| player.team != Some(self.team))
            .filter(|player| player.team.is_none() || (player.overall() >= 60 && player.age <= 33))
            .map(|player| MarketEntry {
                player: player.id,
                club: player.team,
                cost: signing_cost(player),
                free_agent: player.team.is_none(),
            })
            .collect();
        entries.sort_by(|a, b| {
            let overall_a = world.player(a.player).map(|p| p.overall()).unwrap_or(0);
            let overall_b = world.player(b.player).map(|p| p.overall()).unwrap_or(0);
            b.free_agent
                .cmp(&a.free_agent)
                .then(overall_b.cmp(&overall_a))
                .then(a.player.cmp(&b.player))
        });
        entries.truncate(CAREER_MARKET_LIMIT);
        entries
    }

    /// Jugadores fichables (atajo histórico sobre [`Career::market_entries`]).
    pub fn market_candidates(&self, world: &World) -> Vec<PlayerId> {
        self.market_entries(world)
            .into_iter()
            .map(|entry| entry.player)
            .collect()
    }

    /// Ficha un jugador (o agente libre) respetando presupuesto y plantel.
    pub fn sign_player(&mut self, world: &mut World, player: PlayerId) -> Result<String, String> {
        self.require_window()?;
        let target = world.player(player).cloned().ok_or("jugador inexistente")?;
        if target.team == Some(self.team) {
            return Err("ese jugador ya está en tu equipo".into());
        }
        let max_squad = self.max_squad(world);
        let squad_size = self.squad_size(world);
        if squad_size >= max_squad {
            return Err(format!("plantel completo: {squad_size}/{max_squad}"));
        }
        let cost = signing_cost(&target);
        let budget = self.budget(world);
        if budget < cost {
            return Err(format!(
                "presupuesto insuficiente: cuesta {cost} y tenés {budget}"
            ));
        }
        self.check_salary_room(world, player_wage(&target), 0)?;
        let seller = target.team;
        world.transfer_player(player, Some(self.team))?;
        self.contracts.set(
            player,
            Contract::new(CAREER_SIGNING_YEARS, player_wage(&target)),
        );
        if let Some(club) = world.team_mut(self.team) {
            club.budget = club.budget.saturating_sub(cost);
        }
        if let Some(seller) = seller {
            if let Some(club) = world.team_mut(seller) {
                club.budget = club.budget.saturating_add(cost * 3 / 4);
            }
        }
        self.market.ledger.transfer_spend =
            self.market.ledger.transfer_spend.saturating_add(cost);
        self.market.push_news(format!("fichaste a {} por {cost}", target.name));
        Ok(format!(
            "{} fichado por {cost} · presupuesto restante {}",
            target.name,
            budget.saturating_sub(cost)
        ))
    }

    /// Vende un jugador del plantel al mejor comprador posible.
    ///
    /// El comprador es determinista: el club con más presupuesto que pueda
    /// pagar la operación y tenga lugar en el plantel. Si no hay comprador, el
    /// jugador queda libre y el club no recibe dinero.
    pub fn sell_player(&mut self, world: &mut World, player: PlayerId) -> Result<String, String> {
        self.require_window()?;
        let target = world.player(player).cloned().ok_or("jugador inexistente")?;
        if target.team != Some(self.team) {
            return Err("ese jugador no está en tu plantel".into());
        }
        let squad_size = self.squad_size(world);
        if squad_size <= CAREER_MIN_SQUAD {
            return Err(format!(
                "plantel mínimo: no podés vender con {squad_size} jugadores"
            ));
        }
        let fee = player_value(&target) * SELL_FEE_PERCENT / 100;

        let mut buyers: Vec<TeamId> = world
            .teams
            .values()
            // Una selección no ficha: sería un error venderle un jugador.
            .filter(|club| {
                club.id != self.team && !rb_data::international::is_national_team(world, club.id)
            })
            .filter(|club| club.budget >= fee && club.squad.len() < MAX_SQUAD_TARGET)
            .map(|club| club.id)
            .collect();
        buyers.sort_by_key(|id| {
            (
                std::cmp::Reverse(world.team(*id).map(|club| club.budget).unwrap_or(0)),
                id.0,
            )
        });

        match buyers.first().copied() {
            Some(buyer) => {
                world.transfer_player(player, Some(buyer))?;
                self.contracts.remove(player);
                self.status.retain_players(&self.squad_players(world));
                self.individual_training
                    .retain_players(&self.squad_players(world));
                if let Some(club) = world.team_mut(self.team) {
                    club.budget = club.budget.saturating_add(fee);
                }
                if let Some(club) = world.team_mut(buyer) {
                    club.budget = club.budget.saturating_sub(fee);
                }
                self.market.ledger.transfer_income =
                    self.market.ledger.transfer_income.saturating_add(fee);
                self.market.push_news(format!("vendiste a {} por {fee}", target.name));
                Ok(format!(
                    "{} vendido por {fee} · presupuesto {}",
                    target.name,
                    self.budget(world)
                ))
            }
            None => {
                world.transfer_player(player, None)?;
                self.contracts.remove(player);
                self.status.retain_players(&self.squad_players(world));
                self.individual_training
                    .retain_players(&self.squad_players(world));
                self.market
                    .push_news(format!("{} quedó libre", target.name));
                Ok(format!(
                    "{} quedó libre: ningún club pudo pagar {fee}",
                    target.name
                ))
            }
        }
    }

    // -- ventana, negociaciones, cesiones y finanzas -----------------------

    /// Ventana de pases que corresponde a la jornada actual.
    pub fn transfer_window(&self) -> TransferWindow {
        TransferWindow::for_round(self.round, self.total_rounds())
    }

    /// Ofertas entrantes pendientes o resueltas de la ventana actual.
    pub fn market_offers(&self) -> &[TransferOffer] {
        &self.market.incoming
    }

    /// Sincroniza la ventana persistida con la jornada y renueva ofertas al abrir.
    fn sync_market_window(&mut self, world: &World) {
        let window = self.transfer_window();
        if window == self.market.window {
            return;
        }
        self.market.window = window;
        if window.is_open() {
            self.market.incoming = generate_incoming_offers(
                world,
                self.team,
                &self.contracts,
                self.seed ^ self.round as u64,
                self.season,
                self.round,
                MAX_INCOMING_OFFERS,
            );
            self.market.push_news(format!("abrió el {}", window.label()));
        } else {
            self.market.close_window();
        }
    }

    fn require_window(&self) -> Result<(), String> {
        let window = self.transfer_window();
        if window.is_open() {
            Ok(())
        } else {
            Err(format!(
                "el mercado está cerrado (ventana: {})",
                window.label()
            ))
        }
    }

    /// Presupuesto salarial de la temporada: ingresos + margen del club.
    pub fn salary_budget(&self, world: &World) -> u32 {
        self.season_income()
            .saturating_add(self.budget(world) / 2)
            .saturating_add(self.reputation as u32 * 50)
    }

    /// Saldo financiero: caja + ingresos − sueldos del plantel.
    pub fn financial_balance(&self, world: &World) -> i64 {
        self.budget(world) as i64 + self.season_income() as i64 - self.wage_bill() as i64
    }

    fn check_salary_room(
        &self,
        world: &World,
        new_wage: u32,
        old_wage: u32,
    ) -> Result<(), String> {
        let after = self
            .wage_bill()
            .saturating_sub(old_wage)
            .saturating_add(new_wage);
        let cap = self.salary_budget(world);
        if after > cap {
            return Err(format!(
                "presupuesto salarial excedido: {after} de {cap} (liberá sueldos o vendé)"
            ));
        }
        Ok(())
    }

    /// Pedido de renovación del jugador (edad y rendimiento ya aplicados).
    pub fn renewal_demand(&self, world: &World, player: PlayerId) -> Option<ContractDemand> {
        let footballer = world.player(player)?;
        if footballer.team != Some(self.team) {
            return None;
        }
        let appearances = self.appearances.get(&player).copied().unwrap_or(0);
        Some(ContractDemand::for_player(
            footballer,
            self.team,
            world,
            performance_index(footballer, appearances),
        ))
    }

    /// Negocia la renovación: hace una oferta y, si el jugador contraoferta,
    /// la deja pendiente para aceptarla o mejorarla.
    pub fn negotiate_renewal(
        &mut self,
        world: &mut World,
        player: PlayerId,
    ) -> Result<String, String> {
        let contract = self
            .contracts
            .get(player)
            .ok_or("ese jugador no tiene contrato")?;
        let demand = self
            .renewal_demand(world, player)
            .ok_or("ese jugador no está en tu plantel")?;
        let (round, base_wage) = match self.market.pending_renewal(player) {
            Some(pending) => (pending.round + 1, pending.demand.wage),
            None => (0, contract.wage),
        };
        let offer = ContractOffer::new(
            base_wage.saturating_mul(100 + round as u32 * 8) / 100,
            demand.years.max(1),
            contract.wage / 3,
        );
        let name = world
            .player(player)
            .map(|footballer| footballer.name.clone())
            .unwrap_or_default();
        match negotiate_contract(demand, offer, round) {
            NegotiationReply::Accepted => {
                let accepted = ContractDemand {
                    wage: offer.wage,
                    signing_bonus: offer.signing_bonus,
                    ..demand
                };
                self.finalize_renewal(world, player, accepted)?;
                self.market
                    .pending_renewals
                    .retain(|pending| pending.player != player);
                Ok(format!(
                    "{name} renovó: sueldo {} · {} año(s)",
                    offer.wage, offer.years
                ))
            }
            NegotiationReply::Counter(counter) => {
                self.market
                    .pending_renewals
                    .retain(|pending| pending.player != player);
                self.market.pending_renewals.push(PendingRenewal {
                    player,
                    demand: counter,
                    round,
                });
                Ok(format!("{name} pide: {}", counter.label()))
            }
            NegotiationReply::Rejected(reason) => {
                self.market
                    .pending_renewals
                    .retain(|pending| pending.player != player);
                Err(format!("{name} rechazó la renovación: {reason}"))
            }
        }
    }

    /// Acepta el pedido pendiente de un jugador y firma la renovación.
    pub fn accept_renewal_demand(
        &mut self,
        world: &mut World,
        player: PlayerId,
    ) -> Result<String, String> {
        let pending = self
            .market
            .pending_renewal(player)
            .ok_or("no hay contraoferta pendiente de ese jugador")?;
        self.finalize_renewal(world, player, pending.demand)?;
        self.market
            .pending_renewals
            .retain(|entry| entry.player != player);
        let name = world
            .player(player)
            .map(|footballer| footballer.name.clone())
            .unwrap_or_default();
        Ok(format!("{name} renovó: {}", pending.demand.label()))
    }

    fn finalize_renewal(
        &mut self,
        world: &mut World,
        player: PlayerId,
        demand: ContractDemand,
    ) -> Result<(), String> {
        let old_wage = self
            .contracts
            .get(player)
            .map(|contract| contract.wage)
            .unwrap_or(0);
        self.check_salary_room(world, demand.wage, old_wage)?;
        let cost = demand.wage / 2 + demand.signing_bonus;
        let budget = self.budget(world);
        if budget < cost {
            return Err(format!(
                "presupuesto insuficiente para la prima: cuesta {cost} y tenés {budget}"
            ));
        }
        let contract = Contract::new(demand.years, demand.wage)
            .with_clause(demand.release_clause)
            .with_bonuses(
                demand.appearance_bonus,
                demand.goal_bonus,
                demand.win_bonus,
            );
        self.contracts.set(player, contract);
        if let Some(club) = world.team_mut(self.team) {
            club.budget = club.budget.saturating_sub(cost);
        }
        Ok(())
    }

    /// Negocia el fichaje de un jugador de otro club. Si el vendedor
    /// contraoferta, queda pendiente para aceptar o mejorar.
    pub fn negotiate_transfer(
        &mut self,
        world: &mut World,
        player: PlayerId,
    ) -> Result<String, String> {
        self.require_window()?;
        let target = world.player(player).cloned().ok_or("jugador inexistente")?;
        if target.team == Some(self.team) {
            return Err("ese jugador ya está en tu equipo".into());
        }
        if self.squad_size(world) >= self.max_squad(world) {
            return Err(format!(
                "plantel completo: {}/{}",
                self.squad_size(world),
                self.max_squad(world)
            ));
        }
        let name = target.name.clone();
        let Some(seller) = target.team else {
            let cost = signing_cost(&target);
            self.finalize_signing(world, player, cost)?;
            return Ok(format!("{name} fichado como agente libre por {cost}"));
        };
        let seller_squad = world
            .team(seller)
            .map(|club| club.squad.len())
            .unwrap_or(0);
        let asking = asking_price(&target, seller_squad);
        let (round, offer) = match self.market.pending_transfer(player) {
            Some(pending) => (
                pending.round + 1,
                pending
                    .counter
                    .saturating_mul(100 + pending.round as u32 * 5)
                    / 100,
            ),
            None => (0, player_value(&target) * 85 / 100),
        };
        match negotiate_fee(asking, offer, round) {
            FeeReply::Accepted => {
                self.market
                    .pending_transfers
                    .retain(|pending| pending.player != player);
                self.finalize_signing(world, player, offer)?;
                Ok(format!("{name} fichado por {offer}"))
            }
            FeeReply::Counter(counter) => {
                self.market
                    .pending_transfers
                    .retain(|pending| pending.player != player);
                self.market.pending_transfers.push(PendingTransfer {
                    player,
                    seller,
                    asking,
                    counter,
                    round,
                });
                Ok(format!(
                    "el club pide {counter} por {name} (contraoferta pendiente)"
                ))
            }
            FeeReply::Rejected(reason) => {
                self.market
                    .pending_transfers
                    .retain(|pending| pending.player != player);
                Err(format!("no se pudo fichar a {name}: {reason}"))
            }
        }
    }

    /// Acepta la contraoferta pendiente por un jugador.
    pub fn accept_pending_transfer(
        &mut self,
        world: &mut World,
        player: PlayerId,
    ) -> Result<String, String> {
        self.require_window()?;
        let pending = self
            .market
            .pending_transfer(player)
            .ok_or("no hay contraoferta pendiente por ese jugador")?;
        if world.player(player).and_then(|footballer| footballer.team) != Some(pending.seller) {
            self.market
                .pending_transfers
                .retain(|entry| entry.player != player);
            return Err("el jugador ya no está en el club que contraofertó".into());
        }
        self.finalize_signing(world, player, pending.counter)?;
        self.market
            .pending_transfers
            .retain(|entry| entry.player != player);
        Ok(format!("fichaje cerrado por {}", pending.counter))
    }

    fn finalize_signing(
        &mut self,
        world: &mut World,
        player: PlayerId,
        fee: u32,
    ) -> Result<(), String> {
        let target = world.player(player).cloned().ok_or("jugador inexistente")?;
        let demand = ContractDemand::for_player(
            &target,
            self.team,
            world,
            performance_index(&target, 0),
        );
        let total = fee.saturating_add(demand.signing_bonus);
        let budget = self.budget(world);
        if budget < total {
            return Err(format!(
                "presupuesto insuficiente: cuesta {total} (fichaje {fee} + prima {}) y tenés {budget}",
                demand.signing_bonus
            ));
        }
        let old_wage = self
            .contracts
            .get(player)
            .map(|contract| contract.wage)
            .unwrap_or(0);
        self.check_salary_room(world, demand.wage, old_wage)?;
        let seller = target.team;
        world.transfer_player(player, Some(self.team))?;
        let contract = Contract::new(demand.years, demand.wage)
            .with_clause(demand.release_clause)
            .with_bonuses(
                demand.appearance_bonus,
                demand.goal_bonus,
                demand.win_bonus,
            );
        self.contracts.set(player, contract);
        if let Some(club) = world.team_mut(self.team) {
            club.budget = club.budget.saturating_sub(total);
        }
        if let Some(seller) = seller {
            if let Some(club) = world.team_mut(seller) {
                club.budget = club.budget.saturating_add(fee * 3 / 4);
            }
        }
        self.market.ledger.transfer_spend =
            self.market.ledger.transfer_spend.saturating_add(total);
        self.market
            .push_news(format!("fichaste a {} por {fee}", target.name));
        Ok(())
    }

    /// Acepta una oferta entrante (traspaso o cesión) por uno de tus jugadores.
    pub fn accept_incoming_offer(
        &mut self,
        world: &mut World,
        index: usize,
    ) -> Result<String, String> {
        self.require_window()?;
        let offer = *self
            .market
            .incoming
            .get(index)
            .ok_or("oferta inexistente")?;
        if !offer.is_pending() {
            return Err("esa oferta ya se resolvió".into());
        }
        let target = world
            .player(offer.player)
            .cloned()
            .ok_or("jugador inexistente")?;
        if target.team != Some(self.team) {
            return Err("ese jugador ya no está en tu plantel".into());
        }
        if self.squad_size(world) <= CAREER_MIN_SQUAD {
            return Err(format!(
                "plantel mínimo: no podés dejar ir jugadores con {} en el plantel",
                self.squad_size(world)
            ));
        }
        let buyer_budget = world.team(offer.club).map(|club| club.budget).unwrap_or(0);
        if buyer_budget < offer.fee {
            return Err("el club comprador ya no tiene presupuesto".into());
        }
        if self
            .market
            .loans
            .iter()
            .any(|loan| loan.player == offer.player)
        {
            return Err("ese jugador ya está cedido".into());
        }
        match offer.kind {
            OfferKind::Transfer => {
                world.transfer_player(offer.player, Some(offer.club))?;
                self.contracts.remove(offer.player);
            }
            OfferKind::Loan => {
                world.transfer_player(offer.player, Some(offer.club))?;
                self.market.loans.push(LoanDeal {
                    player: offer.player,
                    from: self.team,
                    to: offer.club,
                    fee: offer.fee,
                    wage_share: LOAN_WAGE_SHARE,
                    buy_option: 0,
                    return_season: self.season + 1,
                });
            }
        }
        self.status.retain_players(&self.squad_players(world));
        if let Some(club) = world.team_mut(self.team) {
            club.budget = club.budget.saturating_add(offer.fee);
        }
        if let Some(club) = world.team_mut(offer.club) {
            club.budget = club.budget.saturating_sub(offer.fee);
        }
        self.market.ledger.transfer_income =
            self.market.ledger.transfer_income.saturating_add(offer.fee);
        self.market.incoming[index].status = OfferStatus::Accepted;
        self.market.push_news(format!(
            "{} se fue a {} por {}",
            target.name,
            crate::text::team_name(world, offer.club),
            offer.fee
        ));
        Ok(format!(
            "{} {} por {}",
            target.name,
            offer.kind.label(),
            offer.fee
        ))
    }

    /// Rechaza una oferta entrante.
    pub fn reject_incoming_offer(&mut self, index: usize) -> Result<String, String> {
        let offer = self
            .market
            .incoming
            .get_mut(index)
            .ok_or("oferta inexistente")?;
        if !offer.is_pending() {
            return Err("esa oferta ya se resolvió".into());
        }
        offer.status = OfferStatus::Rejected;
        Ok("oferta rechazada".into())
    }

    /// Contraoferta una oferta entrante: el comprador puede subir o retirarse.
    pub fn counter_incoming_offer(
        &mut self,
        world: &World,
        index: usize,
    ) -> Result<String, String> {
        let offer = *self
            .market
            .incoming
            .get(index)
            .ok_or("oferta inexistente")?;
        if !offer.is_pending() {
            return Err("esa oferta ya se resolvió".into());
        }
        let counter = offer.fee + offer.fee / 5;
        let buyer_budget = world.team(offer.club).map(|club| club.budget).unwrap_or(0);
        let value = world
            .player(offer.player)
            .map(player_value)
            .unwrap_or(offer.fee);
        if counter <= buyer_budget && counter <= value.saturating_mul(2).max(offer.fee) {
            let entry = &mut self.market.incoming[index];
            entry.fee = counter;
            entry.counter_fee = counter;
            Ok(format!("el club mejoró su oferta a {counter}"))
        } else {
            self.market.incoming[index].status = OfferStatus::Rejected;
            Ok("el club no mejoró la oferta y se retiró".into())
        }
    }

    /// Pide una cesión de un jugador de otro club (con opción de compra).
    pub fn request_loan(&mut self, world: &mut World, player: PlayerId) -> Result<String, String> {
        self.require_window()?;
        let target = world.player(player).cloned().ok_or("jugador inexistente")?;
        let seller = target
            .team
            .ok_or("ese jugador es libre: fichalo directamente")?;
        if seller == self.team {
            return Err("ese jugador ya es tuyo".into());
        }
        if self.squad_size(world) >= self.max_squad(world) {
            return Err("plantel completo".into());
        }
        let seller_club = world.team(seller).ok_or("el club dueño no existe")?;
        let better = seller_club
            .squad
            .iter()
            .filter(|id| {
                world
                    .player(**id)
                    .map(|other| other.overall() > target.overall())
                    .unwrap_or(false)
            })
            .count();
        if seller_club.squad.len() <= CAREER_MIN_SQUAD || better < 2 {
            return Err(format!(
                "{} no quiere ceder a {}",
                seller_club.name, target.name
            ));
        }
        let fee = (player_value(&target) * LOAN_FEE_PERCENT / 100).max(1);
        let budget = self.budget(world);
        if budget < fee {
            return Err(format!(
                "presupuesto insuficiente para la cesión: cuesta {fee} y tenés {budget}"
            ));
        }
        world.transfer_player(player, Some(self.team))?;
        self.market.loans.push(LoanDeal {
            player,
            from: seller,
            to: self.team,
            fee,
            wage_share: LOAN_WAGE_SHARE,
            buy_option: player_value(&target) * 120 / 100,
            return_season: self.season + 1,
        });
        if let Some(club) = world.team_mut(self.team) {
            club.budget = club.budget.saturating_sub(fee);
        }
        if let Some(club) = world.team_mut(seller) {
            club.budget = club.budget.saturating_add(fee);
        }
        self.market.ledger.transfer_spend =
            self.market.ledger.transfer_spend.saturating_add(fee);
        self.market
            .push_news(format!("cedido {} por una temporada", target.name));
        Ok(format!(
            "{} llega cedido · cuota {fee} · opción de compra {}",
            target.name,
            player_value(&target) * 120 / 100
        ))
    }

    /// Suma un partido jugado a los once titulares disponibles (rendimiento).
    ///
    /// Devuelve los titulares para que el entrenamiento individual sepa quién
    /// sumó minutos.
    fn register_appearances(&mut self, world: &World) -> Vec<PlayerId> {
        let mut available: Vec<PlayerId> = self
            .squad_players(world)
            .into_iter()
            .filter(|player| self.status.is_available(*player))
            .collect();
        available.sort_by_key(|player| {
            (
                std::cmp::Reverse(world.player(*player).map(|p| p.overall()).unwrap_or(0)),
                player.0,
            )
        });
        let mut starters = Vec::new();
        for player in available.into_iter().take(11) {
            *self.appearances.entry(player).or_insert(0) += 1;
            starters.push(player);
        }
        starters
    }

    /// Devuelve los cedidos a su club de origen antes del cierre de temporada.
    fn return_loans(&mut self, world: &mut World) -> Vec<String> {
        let deals = std::mem::take(&mut self.market.loans);
        let mut news = Vec::new();
        for deal in deals {
            let Some(player) = world.player(deal.player).cloned() else {
                continue;
            };
            if world.transfer_player(deal.player, Some(deal.from)).is_ok() {
                news.push(format!(
                    "{} volvió a {}",
                    player.name,
                    crate::text::team_name(world, deal.from)
                ));
            }
        }
        news
    }

    // -- historial --------------------------------------------------------

    /// Última temporada cerrada, si hay.
    pub fn last_summary(&self) -> Option<CareerSeasonSummary> {
        self.history.last().copied()
    }

    /// Última evaluación de la dirigencia, si hay.
    pub fn last_review(&self) -> Option<&BoardReview> {
        self.reviews.last()
    }

    // -- cantera y desarrollo ---------------------------------------------

    /// Potencial (techo) registrado para un jugador.
    pub fn potential_of(&self, player: PlayerId) -> Option<u8> {
        self.lifecycle.potential(player)
    }

    /// Camada de juveniles del club del usuario en la última temporada.
    pub fn last_intake(&self) -> Option<&YouthIntake> {
        self.last_intake.as_ref()
    }

    /// Retiros del club del usuario en la última temporada.
    pub fn last_retirements(&self) -> &[RetirementRecord] {
        &self.last_retirements
    }

    /// Texto de la pantalla de cantera: camada, juveniles y retiros.
    pub fn academy_lines(&self, world: &World) -> Vec<String> {
        let mut lines = Vec::new();
        match &self.last_intake {
            Some(intake) => {
                lines.push(format!(
                    "{} · {}",
                    crate::text::team_name(world, intake.team),
                    intake.summary()
                ));
                for prospect in &intake.prospects {
                    lines.push(format!(
                        "· [{}] {}",
                        prospect.tier.label(),
                        prospect.label()
                    ));
                }
            }
            None => lines.push(
                "No hay informes de cantera todavía: avanzá una temporada para ver la primera camada."
                    .into(),
            ),
        }
        if !self.last_retirements.is_empty() {
            lines.push("Retiros de la última temporada:".into());
            for record in &self.last_retirements {
                lines.push(format!("· {}", record.label()));
            }
        }
        let potentials = self.lifecycle.potentials().len();
        lines.push(format!(
            "Potenciales registrados: {potentials} jugadores · retiros históricos: {}",
            self.lifecycle.retired().len()
        ));
        lines
    }

    // -- persistencia -----------------------------------------------------

    /// Estado completo de la carrera en JSON legible.
    ///
    /// La semilla se guarda como texto para no perder precisión: un `u64` no
    /// entra en un número JSON sin redondearse por encima de 2^53.
    pub fn to_json(&self) -> Json {
        jobj(vec![
            ("version", jnum(2.0)),
            ("team", jnum(self.team.0 as f64)),
            ("competition", jnum(self.competition.0 as f64)),
            ("season", jnum(self.season as f64)),
            ("round", jnum(self.round as f64)),
            (
                "results",
                jarr(self.results.iter().map(|result| result.to_json()).collect()),
            ),
            ("finished", jbool(self.finished)),
            (
                "history",
                jarr(
                    self.history
                        .iter()
                        .map(|summary| summary.to_json())
                        .collect(),
                ),
            ),
            (
                "reviews",
                jarr(self.reviews.iter().map(BoardReview::to_json).collect()),
            ),
            (
                "objectives",
                jarr(
                    self.objectives
                        .iter()
                        .map(|objective| objective_to_json(*objective))
                        .collect(),
                ),
            ),
            ("reputation", jnum(self.reputation as f64)),
            (
                "cup",
                self.cup.map(|cup| jnum(cup.0 as f64)).unwrap_or(Json::Null),
            ),
            ("qualified_for_cup", jbool(self.qualified_for_cup)),
            ("contracts", self.contracts.to_json()),
            ("manager_years", jnum(self.manager_years as f64)),
            ("manager_wage", jnum(self.manager_wage as f64)),
            ("status", self.status.to_json()),
            (
                "trophies",
                jarr(self.trophies.iter().map(CareerTrophy::to_json).collect()),
            ),
            (
                "job_offers",
                jarr(self.job_offers.iter().map(|offer| offer.to_json()).collect()),
            ),
            (
                "last_news",
                jarr(self.last_news.iter().cloned().map(Json::Str).collect()),
            ),
            (
                "appearances",
                Json::Obj(
                    self.appearances
                        .iter()
                        .map(|(player, count)| (player.0.to_string(), jnum(*count as f64)))
                        .collect(),
                ),
            ),
            ("market", self.market.to_json()),
            ("lifecycle", self.lifecycle.to_json()),
            (
                "last_intake",
                self.last_intake
                    .as_ref()
                    .map(|intake| intake.to_json())
                    .unwrap_or(Json::Null),
            ),
            (
                "last_retirements",
                jarr(
                    self.last_retirements
                        .iter()
                        .map(|record| record.to_json())
                        .collect(),
                ),
            ),
            (
                "training_focus",
                self.training_focus
                    .map(|focus| jstr(focus.key()))
                    .unwrap_or(Json::Null),
            ),
            ("individual_training", self.individual_training.to_json()),
            ("morale", jnum(self.morale as f64)),
            ("board_confidence", jnum(self.board_confidence as f64)),
            ("staff", self.staff.to_json()),
            (
                "national_offers",
                jarr(
                    self.national_offers
                        .iter()
                        .map(NationalOffer::to_json)
                        .collect(),
                ),
            ),
            (
                "national_team",
                self.national_team
                    .map(|team| jnum(team.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            (
                "national_records",
                jarr(
                    self.national_records
                        .iter()
                        .map(NationalRecord::to_json)
                        .collect(),
                ),
            ),
            (
                "national_trophies",
                jarr(
                    self.national_trophies
                        .iter()
                        .map(CareerTrophy::to_json)
                        .collect(),
                ),
            ),
            (
                "last_talk",
                self.last_talk
                    .as_ref()
                    .map(TalkOutcome::to_json)
                    .unwrap_or(Json::Null),
            ),
            (
                "last_talk_round",
                self.last_talk_round
                    .map(|round| jnum(round as f64))
                    .unwrap_or(Json::Null),
            ),
            ("seed", jstr(self.seed.to_string())),
            ("season_state", self.season_state.to_json()),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            team: TeamId(ju32_of(j, "team")?),
            competition: CompetitionId(ju32_of(j, "competition")?),
            season: ji32_of(j, "season")?,
            round: jusize_of(j, "round")?,
            results: jarr_field(j, "results")?
                .iter()
                .map(CareerMatch::from_json)
                .collect::<Result<_, _>>()?,
            finished: jbool_of(j, "finished")?,
            history: jarr_field(j, "history")?
                .iter()
                .map(CareerSeasonSummary::from_json)
                .collect::<Result<_, _>>()?,
            reviews: jarr_field(j, "reviews")?
                .iter()
                .map(BoardReview::from_json)
                .collect::<Result<_, _>>()?,
            objectives: jarr_field(j, "objectives")?
                .iter()
                .map(objective_from_json)
                .collect::<Result<_, _>>()?,
            reputation: ju8_of(j, "reputation")?,
            cup: opt_u32(j, "cup")?.map(CompetitionId),
            qualified_for_cup: jbool_of(j, "qualified_for_cup")?,
            contracts: match j.get("contracts") {
                None | Some(Json::Null) => ContractBook::new(),
                Some(value) => ContractBook::from_json(value)?,
            },
            manager_years: j
                .get("manager_years")
                .and_then(|value| value.as_f64())
                .unwrap_or(CAREER_MANAGER_START_YEARS as f64) as u8,
            manager_wage: j
                .get("manager_wage")
                .and_then(|value| value.as_f64())
                .unwrap_or(200.0) as u32,
            status: match j.get("status") {
                None | Some(Json::Null) => SquadStatus::new(),
                Some(value) => SquadStatus::from_json(value)?,
            },
            trophies: jarr_field(j, "trophies")?
                .iter()
                .map(CareerTrophy::from_json)
                .collect::<Result<_, _>>()?,
            job_offers: match j.get("job_offers") {
                None | Some(Json::Null) => Vec::new(),
                Some(value) => value
                    .as_arr()
                    .ok_or("'job_offers' no es una lista")?
                    .iter()
                    .map(JobOffer::from_json)
                    .collect::<Result<_, _>>()?,
            },
            last_news: match j.get("last_news") {
                None | Some(Json::Null) => Vec::new(),
                Some(value) => value
                    .as_arr()
                    .ok_or("'last_news' no es una lista")?
                    .iter()
                    .map(|item| {
                        item.as_str()
                            .map(|text| text.to_string())
                            .ok_or("noticia sin texto")
                    })
                    .collect::<Result<_, _>>()?,
            },
            appearances: match j.get("appearances") {
                None | Some(Json::Null) => BTreeMap::new(),
                Some(value) => {
                    let fields = value.as_obj().ok_or("'appearances' no es un objeto")?;
                    let mut map = BTreeMap::new();
                    for (key, count) in fields {
                        let player: u32 = key
                            .parse()
                            .map_err(|_| format!("id inválido en apariciones: {key}"))?;
                        map.insert(PlayerId(player), count.as_f64().unwrap_or(0.0) as u32);
                    }
                    map
                }
            },
            market: match j.get("market") {
                None | Some(Json::Null) => TransferMarket::new(),
                Some(value) => TransferMarket::from_json(value)?,
            },
            lifecycle: match j.get("lifecycle") {
                None | Some(Json::Null) => PlayerLifecycle::new(career_lifecycle_config()),
                Some(value) => PlayerLifecycle::from_json(value)?,
            },
            last_intake: match j.get("last_intake") {
                None | Some(Json::Null) => None,
                Some(value) => Some(YouthIntake::from_json(value)?),
            },
            last_retirements: match j.get("last_retirements") {
                None | Some(Json::Null) => Vec::new(),
                Some(value) => Vec::<RetirementRecord>::from_json(value)?,
            },
            // Campos nuevos de la profundidad de carrera: los guardados viejos
            // no los tienen y vuelven a sus valores por defecto.
            training_focus: j
                .get("training_focus")
                .and_then(|value| value.as_str())
                .and_then(TrainingFocus::from_key),
            // Los guardados viejos no tienen planes individuales: arrancan vacíos.
            individual_training: match j.get("individual_training") {
                None | Some(Json::Null) => IndividualTrainingBook::new(),
                Some(value) => IndividualTrainingBook::from_json(value)?,
            },
            morale: j
                .get("morale")
                .and_then(|value| value.as_f64())
                .map(|value| (value as i16).clamp(-10, 10))
                .unwrap_or(0),
            board_confidence: j
                .get("board_confidence")
                .and_then(|value| value.as_f64())
                .map(|value| (value as i16).clamp(BOARD_CONFIDENCE_MIN, BOARD_CONFIDENCE_MAX))
                .unwrap_or(BOARD_CONFIDENCE_START),
            staff: match j.get("staff") {
                None | Some(Json::Null) => CoachingStaff::default(),
                Some(value) => CoachingStaff::from_json(value)?,
            },
            national_offers: match j.get("national_offers") {
                None | Some(Json::Null) => Vec::new(),
                Some(value) => value
                    .as_arr()
                    .ok_or("'national_offers' no es una lista")?
                    .iter()
                    .map(NationalOffer::from_json)
                    .collect::<Result<_, _>>()?,
            },
            national_team: opt_u32(j, "national_team")?.map(TeamId),
            // Palmarés e historial de selección: opcionales para guardados viejos.
            national_records: match j.get("national_records") {
                None | Some(Json::Null) => Vec::new(),
                Some(value) => value
                    .as_arr()
                    .ok_or("'national_records' no es una lista")?
                    .iter()
                    .map(NationalRecord::from_json)
                    .collect::<Result<_, _>>()?,
            },
            national_trophies: match j.get("national_trophies") {
                None | Some(Json::Null) => Vec::new(),
                Some(value) => value
                    .as_arr()
                    .ok_or("'national_trophies' no es una lista")?
                    .iter()
                    .map(CareerTrophy::from_json)
                    .collect::<Result<_, _>>()?,
            },
            last_talk: match j.get("last_talk") {
                None | Some(Json::Null) => None,
                Some(value) => Some(TalkOutcome::from_json(value)?),
            },
            last_talk_round: j
                .get("last_talk_round")
                .and_then(|value| value.as_f64())
                .map(|value| value as usize),
            seed: u64_text(j, "seed")?,
            season_state: Season::from_json(jfield(j, "season_state")?)?,
        })
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
            }
        }
        std::fs::write(path, self.to_json().to_string_pretty())
            .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let contents = std::fs::read_to_string(path)
            .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        let json = rb_core::json::parse(&contents)
            .map_err(|e| format!("JSON inválido en {}: {e}", path.display()))?;
        Self::from_json(&json)
    }

    /// Guarda la carrera en `dir/<nombre>.json`.
    pub fn save_named(&self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        let path = dir.join(format!("{}.json", sanitize_name(name)));
        self.save(&path)?;
        Ok(path)
    }
}

/// Directorio de carreras guardadas dentro del directorio de partidas.
pub fn careers_dir(base: &Path) -> PathBuf {
    base.join(CAREER_SAVE_SUBDIR)
}

/// Partida de carrera completa: el mundo y la carrera en un solo JSON.
///
/// Se guardan juntos para que cargar una carrera restaure exactamente el mismo
/// mundo (planteles, presupuestos y competiciones) con el que se jugó.
#[derive(Debug, Clone)]
pub struct CareerSave {
    pub world: World,
    pub career: Career,
}

impl CareerSave {
    pub fn to_json(&self) -> Json {
        jobj(vec![
            ("version", jnum(1.0)),
            ("world", self.world.to_json()),
            ("career", self.career.to_json()),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            world: World::from_json(jfield(j, "world")?)?,
            career: Career::from_json(jfield(j, "career")?)?,
        })
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
            }
        }
        std::fs::write(path, self.to_json().to_string_pretty())
            .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let contents = std::fs::read_to_string(path)
            .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        let json = rb_core::json::parse(&contents)
            .map_err(|e| format!("JSON inválido en {}: {e}", path.display()))?;
        Self::from_json(&json)
    }

    /// Guarda la partida en `dir/<nombre>.json`.
    pub fn save_named(&self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        let path = dir.join(format!("{}.json", sanitize_name(name)));
        self.save(&path)?;
        Ok(path)
    }
}

// ---------------------------------------------------------------------------
// Mercado
// ---------------------------------------------------------------------------

/// Valor de mercado aproximado: overall² ajustado por edad.
pub fn player_value(player: &Player) -> u32 {
    let overall = player.overall() as u32;
    let age_factor: u32 = match player.age {
        0..=23 => 140,
        24..=28 => 120,
        29..=31 => 90,
        32..=34 => 60,
        _ => 35,
    };
    (overall * overall / 4) * age_factor / 100
}

/// Costo de fichar a un jugador: valor de mercado o prima de agente libre.
pub fn signing_cost(player: &Player) -> u32 {
    let value = player_value(player);
    let cost = if player.team.is_none() {
        value * FREE_AGENT_FEE_PERCENT / 100
    } else {
        value
    };
    cost.max(1)
}

// ---------------------------------------------------------------------------
// Dirigencia
// ---------------------------------------------------------------------------

/// Objetivos que fija la dirigencia según la jerarquía del club en su liga.
///
/// El club se ubica por reputación (1 = el más reputado); si se espera que
/// pelee arriba se le pide un top N, si se espera que pelee abajo solo se le
/// pide no descender. Los tres mejores también juegan por la copa.
pub fn board_objectives(
    world: &World,
    team: TeamId,
    competition: CompetitionId,
) -> Vec<BoardObjective> {
    let Some(league) = world.competition(competition) else {
        return vec![BoardObjective::AvoidRelegation];
    };
    let team_count = league.teams.len().max(2);
    let reputation = world.team(team).map(|club| club.reputation).unwrap_or(50);
    let expected = 1 + league
        .teams
        .iter()
        .filter(|other| world.team(**other).map(|club| club.reputation).unwrap_or(0) > reputation)
        .count();
    let expected = expected.min(team_count);

    let mut objectives = Vec::new();
    if expected <= (team_count / 2).max(1) {
        let target = expected.saturating_sub(2).max(1);
        objectives.push(BoardObjective::FinishTop(target));
    } else {
        objectives.push(BoardObjective::AvoidRelegation);
    }
    if expected <= 3 {
        objectives.push(BoardObjective::WinCup);
    }
    objectives
}

/// ¿Se cumplió `objective`? `relegated` indica descenso y `cup_won` la copa.
pub fn evaluate_objective(
    objective: BoardObjective,
    position: usize,
    relegated: bool,
    cup_won: bool,
) -> bool {
    match objective {
        BoardObjective::FinishTop(limit) => position >= 1 && position <= limit,
        BoardObjective::AvoidRelegation => !relegated,
        BoardObjective::WinCup => cup_won,
    }
}

/// Premio de la dirigencia: siempre paga algo por temporada jugada, y suma por
/// posición, objetivos, copa y ascenso; descuenta reputación si hubo descenso.
pub fn board_award(
    position: usize,
    team_count: usize,
    objectives_met: usize,
    objectives_total: usize,
    cup_won: bool,
    promoted: bool,
    relegated: bool,
) -> BoardAward {
    let team_count = team_count.max(1);
    let position = position.clamp(1, team_count);
    let mut budget: u32 = 800 + (team_count + 1 - position) as u32 * 300;
    if cup_won {
        budget = budget.saturating_add(2_000);
    }
    if promoted {
        budget = budget.saturating_add(1_500);
    }
    if relegated {
        budget = budget.saturating_sub(500);
    }

    let mut reputation: i8 = 0;
    if objectives_total > 0 {
        if objectives_met == objectives_total {
            budget = budget.saturating_add(1_500);
            reputation += 4;
        } else if objectives_met == 0 {
            reputation -= 4;
        } else {
            reputation += 1;
        }
    }
    if position == 1 {
        reputation += 2;
    }
    if promoted {
        reputation += 2;
    }
    if relegated {
        reputation -= 3;
    }
    BoardAward {
        budget,
        reputation: reputation.clamp(-9, 9),
    }
}

/// Reacción textual de la dirigencia al cierre de temporada.
///
/// Refleja el cumplimiento de objetivos en el mensaje que ve el jugador; el
/// premio económico sigue saliendo de [`board_award`].
pub fn board_reaction(
    objectives_met: usize,
    objectives_total: usize,
    position: usize,
    team_count: usize,
    cup_won: bool,
    relegated: bool,
    award: &BoardAward,
) -> String {
    let mut parts = Vec::new();
    if relegated {
        parts.push("La dirigencia está muy disconforme con el descenso.".to_string());
    } else if objectives_total > 0 && objectives_met == objectives_total {
        parts.push("La dirigencia está satisfecha: todos los objetivos cumplidos.".to_string());
    } else if objectives_total > 0 && objectives_met == 0 {
        parts.push("La dirigencia está decepcionada: ningún objetivo cumplido.".to_string());
    } else {
        parts.push(format!(
            "La dirigencia esperaba más: {objectives_met}/{objectives_total} objetivos."
        ));
    }
    if cup_won {
        parts.push("El título de copa fortalece tu posición.".to_string());
    }
    if position == 1 && team_count > 0 {
        parts.push("El título de liga es un golpe de autoridad.".to_string());
    }
    parts.push(format!(
        "Premio {} · reputación {:+}.",
        award.budget, award.reputation
    ));
    parts.join(" ")
}

/// Contratos iniciales del plantel: años y sueldo deterministas por semilla.
pub fn initial_contracts(world: &World, team: TeamId, seed: u64) -> ContractBook {
    let mut book = ContractBook::new();
    let Some(club) = world.team(team) else {
        return book;
    };
    for player in &club.squad {
        let Some(footballer) = world.player(*player) else {
            continue;
        };
        let mut rng = Rng::from_parts(seed, player.0 as u64 ^ 0xC0A7_2017);
        let years = rng.range_u32(1, CONTRACT_MAX_YEARS as u32) as u8;
        book.set(*player, Contract::new(years, player_wage(footballer)));
    }
    book
}

// ---------------------------------------------------------------------------
// Serialización de la carrera
// ---------------------------------------------------------------------------

impl CareerMatch {
    fn to_json(self) -> Json {
        jobj(vec![
            ("round", jnum(self.round as f64)),
            ("home", jnum(self.home.0 as f64)),
            ("away", jnum(self.away.0 as f64)),
            ("home_goals", jnum(self.home_goals as f64)),
            ("away_goals", jnum(self.away_goals as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            round: jusize_of(j, "round")?,
            home: TeamId(ju32_of(j, "home")?),
            away: TeamId(ju32_of(j, "away")?),
            home_goals: ju8_of(j, "home_goals")?,
            away_goals: ju8_of(j, "away_goals")?,
        })
    }
}

impl CareerSeasonSummary {
    fn to_json(self) -> Json {
        jobj(vec![
            ("season", jnum(self.season as f64)),
            ("position", jnum(self.position as f64)),
            ("champion", jnum(self.champion.0 as f64)),
            (
                "cup_champion",
                self.cup_champion
                    .map(|team| jnum(team.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            ("points", jnum(self.points as f64)),
            ("played", jnum(self.played as f64)),
            ("awards", self.awards.to_json()),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            season: ji32_of(j, "season")?,
            position: jusize_of(j, "position")?,
            champion: TeamId(ju32_of(j, "champion")?),
            cup_champion: opt_u32(j, "cup_champion")?.map(TeamId),
            points: ju32_of(j, "points")?,
            played: ju32_of(j, "played")?,
            awards: match j.get("awards") {
                None | Some(Json::Null) => SeasonAwards::default(),
                Some(value) => SeasonAwards::from_json(value)?,
            },
        })
    }
}

impl BoardReview {
    fn to_json(&self) -> Json {
        jobj(vec![
            ("season", jnum(self.season as f64)),
            ("position", jnum(self.position as f64)),
            ("champion", jnum(self.champion.0 as f64)),
            (
                "cup_champion",
                self.cup_champion
                    .map(|team| jnum(team.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            (
                "objectives",
                jarr(
                    self.objectives
                        .iter()
                        .map(|objective| objective_to_json(*objective))
                        .collect(),
                ),
            ),
            (
                "met",
                jarr(self.met.iter().map(|met| jbool(*met)).collect()),
            ),
            ("promoted", jbool(self.promoted)),
            ("relegated", jbool(self.relegated)),
            ("cup_qualified", jbool(self.cup_qualified)),
            ("budget_award", jnum(self.budget_award as f64)),
            ("reputation_change", jnum(self.reputation_change as f64)),
            ("wage_bill", jnum(self.wage_bill as f64)),
            ("season_income", jnum(self.season_income as f64)),
            ("board_message", jstr(self.board_message.clone())),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            season: ji32_of(j, "season")?,
            position: jusize_of(j, "position")?,
            champion: TeamId(ju32_of(j, "champion")?),
            cup_champion: opt_u32(j, "cup_champion")?.map(TeamId),
            objectives: jarr_field(j, "objectives")?
                .iter()
                .map(objective_from_json)
                .collect::<Result<_, _>>()?,
            met: jarr_field(j, "met")?
                .iter()
                .map(|value| value.as_bool().ok_or("objetivo sin booleano"))
                .collect::<Result<_, _>>()?,
            promoted: jbool_of(j, "promoted")?,
            relegated: jbool_of(j, "relegated")?,
            cup_qualified: jbool_of(j, "cup_qualified")?,
            budget_award: ju32_of(j, "budget_award")?,
            reputation_change: ji32_of(j, "reputation_change")? as i8,
            wage_bill: j.get("wage_bill").and_then(|v| v.as_f64()).unwrap_or(0.0) as u32,
            season_income: j
                .get("season_income")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u32,
            board_message: j
                .get("board_message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        })
    }
}

impl CareerTrophy {
    fn to_json(&self) -> Json {
        jobj(vec![
            ("season", jnum(self.season as f64)),
            ("competition", jnum(self.competition.0 as f64)),
            ("name", jstr(self.name.clone())),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            season: ji32_of(j, "season")?,
            competition: CompetitionId(ju32_of(j, "competition")?),
            name: jstr_of(j, "name")?,
        })
    }
}

impl JobOffer {
    fn to_json(self) -> Json {
        jobj(vec![
            ("club", jnum(self.club.0 as f64)),
            ("competition", jnum(self.competition.0 as f64)),
            ("wage", jnum(self.wage as f64)),
            ("years", jnum(self.years as f64)),
            ("prestige", jnum(self.prestige as f64)),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            club: TeamId(ju32_of(j, "club")?),
            competition: CompetitionId(ju32_of(j, "competition")?),
            wage: ju32_of(j, "wage")?,
            years: ju8_of(j, "years")?,
            prestige: ju8_of(j, "prestige")?,
        })
    }
}

fn objective_to_json(objective: BoardObjective) -> Json {
    match objective {
        BoardObjective::FinishTop(limit) => jobj(vec![
            ("kind", jstr("finish_top")),
            ("limit", jnum(limit as f64)),
        ]),
        BoardObjective::AvoidRelegation => jobj(vec![("kind", jstr("avoid_relegation"))]),
        BoardObjective::WinCup => jobj(vec![("kind", jstr("win_cup"))]),
    }
}

fn objective_from_json(j: &Json) -> Result<BoardObjective, String> {
    match jstr_of(j, "kind")?.as_str() {
        "finish_top" => Ok(BoardObjective::FinishTop(ju32_of(j, "limit")? as usize)),
        "avoid_relegation" => Ok(BoardObjective::AvoidRelegation),
        "win_cup" => Ok(BoardObjective::WinCup),
        other => Err(format!("objetivo desconocido '{other}'")),
    }
}

// ---------------------------------------------------------------------------
// Ascensos y descensos
// ---------------------------------------------------------------------------

/// Aplica el reporte de fin de temporada a las ligas del mundo: cada equipo
/// descendido baja una división y cada ascendido sube una. Los tamaños de las
/// ligas no cambian (se intercambian los equipos).
fn apply_division_changes(world: &mut World, report: &SeasonReport) {
    let mut leagues: Vec<CompetitionId> = world
        .competitions
        .values()
        .filter(|competition| competition.kind == CompetitionKind::League)
        .map(|competition| competition.id)
        .collect();
    if leagues.len() < 2 {
        return;
    }
    leagues.sort_by_key(|id| {
        (
            world
                .competition(*id)
                .map(|competition| competition.level)
                .unwrap_or(1),
            id.0,
        )
    });

    let mut moves: Vec<(TeamId, CompetitionId, CompetitionId)> = Vec::new();
    for team in &report.relegated {
        if let Some(pair) = division_pair(world, &leagues, *team, true) {
            moves.push((*team, pair.0, pair.1));
        }
    }
    for team in &report.promoted {
        if let Some(pair) = division_pair(world, &leagues, *team, false) {
            moves.push((*team, pair.0, pair.1));
        }
    }

    for (team, from, to) in moves {
        if let Some(competition) = world.competition_mut(from) {
            competition.teams.retain(|other| *other != team);
        }
        if let Some(competition) = world.competition_mut(to) {
            if !competition.teams.contains(&team) {
                competition.teams.push(team);
            }
        }
    }
}

/// Competición actual del equipo y vecina en la dirección pedida.
fn division_pair(
    world: &World,
    leagues: &[CompetitionId],
    team: TeamId,
    down: bool,
) -> Option<(CompetitionId, CompetitionId)> {
    let index = leagues.iter().position(|id| {
        world
            .competition(*id)
            .map(|competition| competition.teams.contains(&team))
            .unwrap_or(false)
    })?;
    let target = if down {
        index + 1
    } else {
        index.checked_sub(1)?
    };
    Some((*leagues.get(index)?, *leagues.get(target)?))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Semilla estable de un partido: depende de la semilla, la jornada y el
/// partido, nunca del orden de iteración de un `HashMap`.
fn match_seed(
    seed: u64,
    round: usize,
    competition: CompetitionId,
    index: usize,
    ordinal: usize,
) -> u64 {
    let mut value = seed.wrapping_add((round as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    value ^= (competition.0 as u64) << 32;
    value ^= (index as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value ^= (ordinal as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
    value
}

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn jnum(value: f64) -> Json {
    Json::Num(value)
}

fn jstr(value: impl Into<String>) -> Json {
    Json::Str(value.into())
}

fn jbool(value: bool) -> Json {
    Json::Bool(value)
}

fn jobj(fields: Vec<(&str, Json)>) -> Json {
    Json::Obj(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn jarr(items: Vec<Json>) -> Json {
    Json::Arr(items)
}

fn jfield<'a>(j: &'a Json, key: &str) -> Result<&'a Json, String> {
    j.get(key).ok_or_else(|| format!("falta el campo '{key}'"))
}

fn jarr_field<'a>(j: &'a Json, key: &str) -> Result<&'a [Json], String> {
    jfield(j, key)?
        .as_arr()
        .ok_or_else(|| format!("'{key}' no es una lista"))
}

fn jstr_of(j: &Json, key: &str) -> Result<String, String> {
    jfield(j, key)?
        .as_str()
        .map(|value| value.to_string())
        .ok_or_else(|| format!("'{key}' no es texto"))
}

fn jbool_of(j: &Json, key: &str) -> Result<bool, String> {
    jfield(j, key)?
        .as_bool()
        .ok_or_else(|| format!("'{key}' no es booleano"))
}

fn jnum_of(j: &Json, key: &str) -> Result<f64, String> {
    jfield(j, key)?
        .as_f64()
        .ok_or_else(|| format!("'{key}' no es número"))
}

fn ju8_of(j: &Json, key: &str) -> Result<u8, String> {
    Ok(jnum_of(j, key)? as u8)
}

fn ju32_of(j: &Json, key: &str) -> Result<u32, String> {
    Ok(jnum_of(j, key)? as u32)
}

fn ji32_of(j: &Json, key: &str) -> Result<i32, String> {
    Ok(jnum_of(j, key)? as i32)
}

fn jusize_of(j: &Json, key: &str) -> Result<usize, String> {
    Ok(jnum_of(j, key)? as usize)
}

fn opt_u32(j: &Json, key: &str) -> Result<Option<u32>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .map(|number| Some(number as u32))
            .ok_or_else(|| format!("'{key}' no es número")),
    }
}

/// Lee un `u64` guardado como texto (o número, por compatibilidad).
fn u64_text(j: &Json, key: &str) -> Result<u64, String> {
    let value = jfield(j, key)?;
    if let Some(text) = value.as_str() {
        return text
            .parse::<u64>()
            .map_err(|_| format!("'{key}' no es un entero"));
    }
    value
        .as_f64()
        .map(|number| number as u64)
        .ok_or_else(|| format!("'{key}' no es número"))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{Competition, CompetitionFormat};

    fn career_for_sample() -> (World, Career) {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let career = Career::new(&world, team, 2017).unwrap();
        (world, career)
    }

    /// Mundo con dos divisiones: primera de 6 y segunda de 4.
    fn two_division_world() -> (World, CompetitionId, CompetitionId, TeamId) {
        let mut world = World::sample();
        let first = world
            .competitions
            .values()
            .find(|competition| competition.kind == CompetitionKind::League)
            .unwrap()
            .id;
        let teams = world.competition(first).unwrap().teams.clone();
        let rules = world.competition(first).unwrap().rules.clone();
        let format = world.competition(first).unwrap().format.clone();

        let second_id = world.alloc_competition_id();
        let mut second = Competition::empty(second_id);
        second.name = "Segunda División".into();
        second.short_name = "SD".into();
        second.kind = CompetitionKind::League;
        second.level = 2;
        second.rules = rules;
        second.format = CompetitionFormat { legs: 1, ..format };
        second.teams = teams[6..].to_vec();
        world.add_competition(second);

        let first_competition = world.competition_mut(first).unwrap();
        first_competition.teams.truncate(6);
        first_competition.level = 1;

        let team = teams[8]; // juega en segunda
        (world, first, second_id, team)
    }

    #[test]
    fn new_requires_team_in_competition() {
        let world = World::sample();
        assert!(Career::new(&world, TeamId(9_999), 1).is_err());
        let team = *world.teams.keys().next().unwrap();
        assert!(Career::new(&world, team, 1).is_ok());
    }

    #[test]
    fn playing_a_matchday_updates_the_shared_table() {
        let (mut world, mut career) = career_for_sample();
        let first = career.play_next_round(&mut world, 5).unwrap();
        assert!(!first.is_empty());
        // La tabla sale de rb-comp: no hay una copia propia en la carrera.
        let table = career.table(&world);
        assert!(table.entries().iter().any(|entry| entry.played > 0));
        assert!(career.position(&world) >= 1);
        assert_eq!(career.round, 1);
        assert_eq!(career.results.len(), first.len());
        assert_eq!(career.season_state().played_count(), career.results.len());
    }

    #[test]
    fn next_match_previews_the_career_fixture() {
        let (_world, career) = career_for_sample();
        let next = career.next_match().expect("hay próximo partido");
        assert!(next.involves(career.team));
        let rival = career.next_rival().expect("hay rival");
        assert!(next.home == rival || next.away == rival);
        assert_eq!(next.date, career.next_date().unwrap());
    }

    #[test]
    fn planned_matchday_plays_with_plans_and_is_deterministic() {
        let (mut world, mut career) = career_for_sample();
        let mut twin_world = world.clone();
        let mut twin = Career::new(&twin_world, career.team, 2017).unwrap();
        let mut book = GamePlanBook::new();
        book.set_plan(
            career.team,
            rb_sim::TacticalPreset::HighPress.instructions(),
            rb_sim::TeamOrders::new(),
        );

        let a = career
            .play_next_round_with_plans(&mut world, 9, &book, CoachSettings::default())
            .unwrap();
        let b = twin
            .play_next_round_with_plans(&mut twin_world, 9, &book, CoachSettings::default())
            .unwrap();
        assert_eq!(a, b, "misma semilla y mismo plan => mismo marcador");
        assert_eq!(career.round, 1);
        // La fecha se registró completa, igual que con la simulación rápida.
        assert_eq!(career.season_state().played_count(), career.results.len());
        assert!(a.iter().any(|m| m.home == career.team || m.away == career.team));
    }

    #[test]
    fn window_result_is_injected_into_the_round_and_the_table() {
        let (mut world, mut career) = career_for_sample();
        let (competition, index, scheduled) =
            career.next_match_fixture().expect("hay próximo partido");
        // El partido de la ventana pertenece a la fecha en curso.
        assert_eq!(Some(scheduled.date), career.next_date());
        let team_home = scheduled.home == career.team;
        let injected =
            MatchResult::new(if team_home { 3 } else { 1 }, if team_home { 1 } else { 3 });

        let played = career
            .play_next_round_with_plans_and_result(
                &mut world,
                21,
                &GamePlanBook::new(),
                CoachSettings::default(),
                Some((competition, index, injected)),
            )
            .unwrap();

        // El marcador jugado se registra tal cual (sin volver a simularlo).
        let own = played
            .iter()
            .find(|m| m.home == career.team || m.away == career.team)
            .expect("el equipo jugó la fecha");
        assert_eq!((own.home, own.away), (scheduled.home, scheduled.away));
        assert_eq!(
            (own.home_goals, own.away_goals),
            (injected.home_goals, injected.away_goals)
        );

        // La tabla de rb-comp refleja el resultado y el resto de la fecha jugó.
        let entry = career
            .table(&world)
            .entries()
            .iter()
            .find(|entry| entry.team == career.team)
            .cloned()
            .expect("el equipo está en la tabla");
        assert_eq!(entry.played, 1);
        assert_eq!((entry.goals_for, entry.goals_against), (3, 1));
        assert_eq!(entry.points, 3);
        assert_eq!(career.round, 1);
        assert_eq!(career.season_state().played_count(), played.len());
        assert!(played.iter().all(|m| m.round == 0));
    }

    #[test]
    fn window_injuries_leave_the_player_out_and_are_discounted_once() {
        let (mut world, mut career) = career_for_sample();
        let (competition, index, _) = career
            .next_match_fixture()
            .expect("hay próximo partido");
        let player = career.squad_players(&world)[2];
        let injury = MatchInjury {
            team: career.team,
            player,
            severe: true,
            minute: 12.0,
        };
        career
            .play_next_round_with_window_result_and_injuries(
                &mut world,
                21,
                &GamePlanBook::new(),
                CoachSettings::default(),
                Some(InjectedResult {
                    team: career.team,
                    competition,
                    index,
                    result: MatchResult::new(1, 1),
                }),
                &[injury],
            )
            .unwrap();

        let registered = career
            .status
            .injury(player)
            .expect("la lesión del partido queda registrada");
        assert_eq!(registered, Injury::from_match_injury(true));
        assert!(!career.status.is_available(player));
        // La lesión nueva no se descuenta en el mismo partido en que ocurrió.
        assert_eq!(
            registered.matches_out,
            Injury::from_match_injury(true).matches_out
        );

        // La fecha siguiente la descuenta exactamente una vez.
        career.play_next_round(&mut world, 22).unwrap();
        assert_eq!(
            career.status.injury(player).map(|injury| injury.matches_out),
            Some(registered.matches_out - 1),
            "sin doble descuento"
        );
    }

    #[test]
    fn window_injuries_only_touch_the_users_squad() {
        let (world, mut career) = career_for_sample();
        let squad = career.squad_players(&world);
        let own = squad[3];
        let outsider = world
            .teams
            .values()
            .find(|team| team.id != career.team)
            .and_then(|team| team.squad.first())
            .copied()
            .expect("otro equipo con plantel");
        assert!(!squad.contains(&outsider));
        let injuries = [
            MatchInjury {
                team: career.team,
                player: own,
                severe: false,
                minute: 5.0,
            },
            MatchInjury {
                team: career.team,
                player: outsider,
                severe: true,
                minute: 6.0,
            },
        ];
        let news = career.register_window_injuries(&world, &injuries);
        assert_eq!(news.len(), 1, "sólo se registra la del plantel propio");
        assert_eq!(
            career.status.injury(own),
            Some(Injury::from_match_injury(false))
        );
        assert_eq!(career.status.injury(outsider), None);
    }

    #[test]
    fn a_round_without_window_injuries_does_not_touch_the_medical_book() {
        let (world, mut career) = career_for_sample();
        // Un amistoso (o cualquier partido sin parte de lesiones) llega sin
        // lesiones: registrar la lista vacía no cambia el parte médico.
        let before = career.status.clone();
        assert!(career.register_window_injuries(&world, &[]).is_empty());
        assert_eq!(career.status, before);
    }

    #[test]
    fn simulated_round_scores_goals_and_saves_progress() {
        let (mut world, mut career) = career_for_sample();
        let played = career.play_next_round(&mut world, 5).unwrap();
        // La simulación rápida de la fecha no devuelve todos 0-0.
        assert!(
            played.iter().any(|m| m.home_goals + m.away_goals > 0),
            "fecha sin goles: {played:?}"
        );
        assert_eq!(career.round, 1);
        let pack = CareerSave {
            world: world.clone(),
            career: career.clone(),
        };
        let loaded = CareerSave::from_json(&pack.to_json()).unwrap();
        assert_eq!(loaded.career.round, career.round);
        assert_eq!(loaded.career.results, career.results);
        assert_eq!(
            loaded.career.table(&loaded.world).sorted()[0].points,
            career.table(&world).sorted()[0].points
        );
    }

    #[test]
    fn simulate_rest_finishes_the_season() {
        let (mut world, mut career) = career_for_sample();
        let played = career.simulate_rest(&mut world, 11).unwrap();
        assert!(played > 0);
        assert!(career.finished);
        assert_eq!(played, career.season_state().played_count());
        assert_eq!(
            career.season_state().played_count(),
            career.season_state().match_count()
        );
        assert!(career.play_next_round(&mut world, 1).is_err());
        assert!(career
            .season_state()
            .competitions
            .iter()
            .all(|competition| competition.matches.iter().all(|m| m.result.is_some())));
    }

    #[test]
    fn next_season_resets_records_history_and_awards_budget() {
        let (mut world, mut career) = career_for_sample();
        assert!(career.next_season(&mut world).is_err());
        career.simulate_rest(&mut world, 3).unwrap();
        let season = career.season;
        let budget = world.team(career.team).unwrap().budget;
        career.next_season(&mut world).unwrap();
        assert_eq!(career.season, season + 1);
        assert_eq!(career.round, 0);
        assert!(career.results.is_empty());
        assert!(!career.finished);
        assert_eq!(career.history.len(), 1);
        assert_eq!(career.last_summary().unwrap().season, season);
        let after = world.team(career.team).unwrap().budget;
        let review = career.last_review().unwrap();
        assert!(
            after > budget,
            "presupuesto {budget} -> {after} (sueldos {}, ingresos {}, premio {})",
            review.wage_bill,
            review.season_income,
            review.budget_award
        );
        assert!(career.last_review().is_some());
        assert!(!career.objectives.is_empty());
    }

    #[test]
    fn full_season_uses_shared_engine_and_rolls_over() {
        let mut world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut career = Career::new(&world, team, 2017).unwrap();
        // Liga + copa + supercopa viven en la misma temporada compartida.
        assert!(career.season_state().competitions.len() >= 3);
        assert_eq!(career.season, world.meta.season);
        assert_eq!(career.division(&world), 1);

        let played = career.simulate_rest(&mut world, 11).unwrap();
        assert!(career.finished);
        assert_eq!(played, career.season_state().match_count());
        assert!(career.total_rounds() > 0);

        // Todos los equipos de la liga jugaron todos sus partidos.
        let table = career.table(&world);
        let teams = career.team_ids(&world).len() as u32;
        assert!(table
            .entries()
            .iter()
            .all(|entry| entry.played == (teams - 1) * 2));

        let budget = world.team(team).unwrap().budget;
        career.next_season(&mut world).unwrap();
        assert_eq!(career.season, world.meta.season);
        assert_eq!(career.history.len(), 1);
        assert_eq!(career.reviews.len(), 1);
        assert_eq!(career.round, 0);
        let after = world.team(team).unwrap().budget;
        assert!(after > budget, "presupuesto {budget} -> {after}");
        assert!(career.season_state().competitions.len() >= 3);

        // Segunda temporada seguida: la carrera sigue siendo coherente.
        career.simulate_rest(&mut world, 12).unwrap();
        assert!(career.finished);
        career.next_season(&mut world).unwrap();
        assert_eq!(career.history.len(), 2);
        assert_eq!(career.reviews.len(), 2);
        assert_eq!(career.round, 0);
        assert!(!career.finished);
        assert!(world
            .competition(career.competition)
            .unwrap()
            .teams
            .contains(&team));
    }

    #[test]
    fn market_and_signing_respect_budget() {
        let (mut world, mut career) = career_for_sample();
        let candidates = career.market_candidates(&world);
        assert!(!candidates.is_empty());
        let player = candidates[0];

        world.team_mut(career.team).unwrap().budget = 0;
        assert!(career.sign_player(&mut world, player).is_err());

        world.team_mut(career.team).unwrap().budget = 1_000_000;
        let before = world.team(career.team).unwrap().budget;
        career.sign_player(&mut world, player).unwrap();
        assert_eq!(world.player(player).unwrap().team, Some(career.team));
        assert!(world.team(career.team).unwrap().budget < before);
        assert!(world.validate().is_empty());
    }

    #[test]
    fn squad_limit_blocks_signings() {
        let (mut world, mut career) = career_for_sample();
        let size = world.team(career.team).unwrap().squad.len();
        world
            .competition_mut(career.competition)
            .unwrap()
            .rules
            .max_squad = size as u16;
        let player = career.market_candidates(&world)[0];
        assert!(career.sign_player(&mut world, player).is_err());

        world
            .competition_mut(career.competition)
            .unwrap()
            .rules
            .max_squad = (size + 5) as u16;
        world.team_mut(career.team).unwrap().budget = 1_000_000;
        career.sign_player(&mut world, player).unwrap();
        assert_eq!(world.team(career.team).unwrap().squad.len(), size + 1);
    }

    #[test]
    fn selling_credits_budget_and_requires_min_squad() {
        let (mut world, mut career) = career_for_sample();
        // Aseguramos un comprador con presupuesto de sobra.
        let buyer = *world.teams.keys().find(|id| **id != career.team).unwrap();
        world.team_mut(buyer).unwrap().budget = 1_000_000;
        let budget = world.team(career.team).unwrap().budget;
        let player = world.team(career.team).unwrap().squad[0];
        career.sell_player(&mut world, player).unwrap();
        assert!(!world.team(career.team).unwrap().squad.contains(&player));
        assert!(world.team(career.team).unwrap().budget > budget);
        assert!(world.validate().is_empty());

        while world.team(career.team).unwrap().squad.len() > CAREER_MIN_SQUAD {
            let player = world.team(career.team).unwrap().squad[0];
            career.sell_player(&mut world, player).unwrap();
        }
        let player = world.team(career.team).unwrap().squad[0];
        assert!(career.sell_player(&mut world, player).is_err());
    }

    #[test]
    fn free_agents_are_marked_and_cheaper() {
        let (mut world, mut career) = career_for_sample();
        let target = world
            .players
            .values()
            .filter(|player| player.team.is_some() && player.team != Some(career.team))
            .max_by_key(|player| player.overall())
            .unwrap()
            .id;
        world.transfer_player(target, None).unwrap();
        assert!(career.free_agents(&world).contains(&target));

        let entry = career
            .market_entries(&world)
            .into_iter()
            .find(|entry| entry.player == target)
            .unwrap();
        assert!(entry.free_agent);
        assert!(entry.club.is_none());
        assert!(entry.cost < player_value(world.player(target).unwrap()));

        world.team_mut(career.team).unwrap().budget = 100_000;
        career.sign_player(&mut world, target).unwrap();
        assert_eq!(world.player(target).unwrap().team, Some(career.team));
        assert!(career.free_agents(&world).is_empty());
    }

    #[test]
    fn objectives_depend_on_expectations() {
        let world = World::sample();
        let league = world
            .competitions
            .values()
            .find(|competition| competition.kind == CompetitionKind::League)
            .unwrap()
            .id;
        let teams = world.competition(league).unwrap().teams.clone();

        let best = *teams
            .iter()
            .max_by_key(|team| world.team(**team).unwrap().reputation)
            .unwrap();
        let objectives = board_objectives(&world, best, league);
        assert!(objectives
            .iter()
            .any(|objective| matches!(objective, BoardObjective::FinishTop(_))));
        assert!(objectives.contains(&BoardObjective::WinCup));
        assert!(objectives
            .iter()
            .all(|objective| !objective.label().is_empty()));

        let worst = *teams
            .iter()
            .min_by_key(|team| world.team(**team).unwrap().reputation)
            .unwrap();
        let objectives = board_objectives(&world, worst, league);
        assert!(objectives.contains(&BoardObjective::AvoidRelegation));
        assert!(!objectives.contains(&BoardObjective::WinCup));
    }

    #[test]
    fn objectives_are_evaluated() {
        assert!(evaluate_objective(
            BoardObjective::FinishTop(3),
            2,
            false,
            false
        ));
        assert!(!evaluate_objective(
            BoardObjective::FinishTop(3),
            4,
            false,
            false
        ));
        assert!(evaluate_objective(
            BoardObjective::AvoidRelegation,
            8,
            false,
            false
        ));
        assert!(!evaluate_objective(
            BoardObjective::AvoidRelegation,
            8,
            true,
            false
        ));
        assert!(evaluate_objective(BoardObjective::WinCup, 8, false, true));
        assert!(!evaluate_objective(BoardObjective::WinCup, 1, false, false));
    }

    #[test]
    fn board_award_rewards_success() {
        let good = board_award(1, 10, 2, 2, true, false, false);
        let bad = board_award(10, 10, 0, 2, false, false, true);
        assert!(good.budget > bad.budget);
        assert!(good.reputation > 0);
        assert!(bad.reputation < 0);
        // Aun en la peor temporada la dirigencia gira dinero: el club no quiebra.
        assert!(bad.budget > 0);
    }

    #[test]
    fn promotion_and_relegation_update_divisions() {
        let (mut world, first, second, team) = two_division_world();
        let mut career = Career::new(&world, team, 3).unwrap();
        assert_eq!(career.competition, second);
        assert_eq!(career.division(&world), 2);

        career.simulate_rest(&mut world, 9).unwrap();
        assert!(career.finished);

        let first_table = career.standings(first);
        let second_table = career.standings(second);
        assert_eq!(first_table.len(), 6);
        assert_eq!(second_table.len(), 4);
        let relegated: Vec<TeamId> = first_table[first_table.len() - 2..]
            .iter()
            .map(|entry| entry.team)
            .collect();
        let promoted: Vec<TeamId> = second_table[..2].iter().map(|entry| entry.team).collect();

        career.next_season(&mut world).unwrap();

        for team in &relegated {
            assert!(world.competition(second).unwrap().teams.contains(team));
            assert!(!world.competition(first).unwrap().teams.contains(team));
        }
        for team in &promoted {
            assert!(world.competition(first).unwrap().teams.contains(team));
            assert!(!world.competition(second).unwrap().teams.contains(team));
        }
        assert_eq!(world.competition(first).unwrap().teams.len(), 6);
        assert_eq!(world.competition(second).unwrap().teams.len(), 4);

        // La carrera sigue al equipo, haya cambiado de división o no.
        if let Some(division) = [first, second]
            .into_iter()
            .find(|id| world.competition(*id).unwrap().teams.contains(&career.team))
        {
            assert_eq!(career.competition, division);
        }
        assert!(world
            .competition(career.competition)
            .unwrap()
            .teams
            .contains(&career.team));
    }

    #[test]
    fn same_seed_reproduces_the_same_career() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut world_a = world.clone();
        let mut world_b = world.clone();
        let mut career_a = Career::new(&world_a, team, 1234).unwrap();
        let mut career_b = Career::new(&world_b, team, 1234).unwrap();

        career_a.simulate_rest(&mut world_a, 77).unwrap();
        career_b.simulate_rest(&mut world_b, 77).unwrap();
        assert_eq!(career_a.results, career_b.results);
        assert_eq!(career_a.table(&world_a), career_b.table(&world_b));

        career_a.next_season(&mut world_a).unwrap();
        career_b.next_season(&mut world_b).unwrap();
        assert_eq!(career_a.season, career_b.season);
        assert_eq!(career_a.history, career_b.history);
        assert_eq!(career_a.reviews, career_b.reviews);
        assert_eq!(career_a.table(&world_a), career_b.table(&world_b));
        assert_eq!(
            world_a.team(team).unwrap().budget,
            world_b.team(team).unwrap().budget
        );
    }

    #[test]
    fn different_seed_changes_results() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut world_a = world.clone();
        let mut world_b = world.clone();
        let mut career_a = Career::new(&world_a, team, 1).unwrap();
        let mut career_b = Career::new(&world_b, team, 2).unwrap();
        let round_a = career_a.play_next_round(&mut world_a, 5).unwrap();
        let round_b = career_b.play_next_round(&mut world_b, 5).unwrap();
        assert_ne!(round_a, round_b);
    }

    #[test]
    fn player_value_peaks_at_young_age() {
        let world = World::sample();
        let mut player = world.players.values().next().unwrap().clone();
        player.age = 22;
        let young = player_value(&player);
        player.age = 35;
        assert!(young > player_value(&player));
    }

    #[test]
    fn contracts_start_for_every_squad_member() {
        let (world, career) = career_for_sample();
        let squad = world.team(career.team).unwrap().squad.len();
        assert_eq!(career.contracts.len(), squad);
        assert!(career.wage_bill() > 0);
        assert!(career.season_income() > 0);
        assert!(career
            .squad_players(&world)
            .iter()
            .all(|player| career.contract_of(*player).is_some()));
    }

    #[test]
    fn renewing_contract_extends_years_and_charges_budget() {
        let (mut world, mut career) = career_for_sample();
        world.team_mut(career.team).unwrap().budget = 100_000;
        let player = career.squad_players(&world)[0];
        let before = world.team(career.team).unwrap().budget;
        let message = career.renew_contract(&mut world, player).unwrap();
        assert!(!message.is_empty());
        assert_eq!(
            career.contract_of(player).unwrap().years,
            CAREER_RENEWAL_YEARS
        );
        assert!(world.team(career.team).unwrap().budget < before);

        let other = world
            .players
            .values()
            .find(|player| player.team != Some(career.team))
            .unwrap()
            .id;
        assert!(career.renew_contract(&mut world, other).is_err());
    }

    #[test]
    fn manager_contract_renews_only_near_expiry() {
        let (_world, mut career) = career_for_sample();
        assert!(career.renew_manager_contract().is_err());
        career.manager_years = 1;
        career.renew_manager_contract().unwrap();
        assert_eq!(career.manager_years, 2);
    }

    #[test]
    fn next_season_settles_wages_and_reports_board_message() {
        let (mut world, mut career) = career_for_sample();
        career.simulate_rest(&mut world, 7).unwrap();
        let budget = world.team(career.team).unwrap().budget;
        career.next_season(&mut world).unwrap();
        let review = career.last_review().unwrap();
        assert!(review.wage_bill > 0);
        assert!(review.season_income > 0);
        assert!(!review.board_message.is_empty());
        assert!(review.board_message.contains("dirigencia"));
        // Ingresos + premio superan los sueldos en el mundo de ejemplo.
        let after = world.team(career.team).unwrap().budget;
        assert!(
            after > budget,
            "presupuesto {budget} -> {after} (sueldos {}, ingresos {}, premio {})",
            review.wage_bill,
            review.season_income,
            review.budget_award
        );
    }

    #[test]
    fn availability_handicap_reduces_goals_only_with_bajas() {
        let (world, mut career) = career_for_sample();
        let squad = career.squad_players(&world);
        // El castigo aparece con menos de 11 jugadores disponibles: con un
        // plantel de 30 hacen falta muchas bajas para caer ahí.
        let to_injure = squad.len().saturating_sub(9);
        for player in squad.iter().take(to_injure) {
            career.status.injuries.insert(
                *player,
                Injury {
                    kind: crate::contracts::InjuryKind::Muscle,
                    matches_out: 4,
                },
            );
        }
        let mut result = MatchResult::new(3, 0);
        let mut news = Vec::new();
        career.handicap_for_availability(
            &world,
            career.team,
            TeamId(9_999),
            &mut result,
            &mut news,
        );
        assert!(result.home_goals < 3);
        assert!(!news.is_empty());

        let (healthy_world, healthy) = career_for_sample();
        let mut result = MatchResult::new(3, 0);
        let mut news = Vec::new();
        healthy.handicap_for_availability(
            &healthy_world,
            healthy.team,
            TeamId(9_999),
            &mut result,
            &mut news,
        );
        assert_eq!(result.home_goals, 3);
        assert!(news.is_empty());
    }

    #[test]
    fn squad_events_are_deterministic() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut first = Career::new(&world, team, 5).unwrap();
        let mut second = Career::new(&world, team, 5).unwrap();
        let news_first = first.roll_squad_events(&world, 99);
        let news_second = second.roll_squad_events(&world, 99);
        assert_eq!(news_first, news_second);
        assert_eq!(first.status, second.status);
    }

    #[test]
    fn job_offers_can_move_the_manager() {
        let (mut world, mut career) = career_for_sample();
        career.simulate_rest(&mut world, 4).unwrap();
        career.next_season(&mut world).unwrap();
        assert!(
            !career.job_offers.is_empty(),
            "un técnico con buena reputación debe recibir ofertas"
        );
        let offer = career.job_offers[0];
        assert_ne!(offer.club, career.team);
        career.accept_job_offer(&mut world, 0).unwrap();
        assert_eq!(career.team, offer.club);
        assert_eq!(career.round, 0);
        assert!(career.job_offers.is_empty());
        assert!(world
            .competition(offer.competition)
            .unwrap()
            .teams
            .contains(&offer.club));
    }

    #[test]
    fn history_keeps_awards_and_records() {
        let (mut world, mut career) = career_for_sample();
        career.simulate_rest(&mut world, 8).unwrap();
        career.next_season(&mut world).unwrap();
        let summary = career.history[0];
        assert!(summary.awards.mvp.is_some());
        assert!(!summary.awards.lines(&world).is_empty());
        let records = career.records();
        assert_eq!(
            records.best_position.map(|(_, position)| position),
            Some(summary.position)
        );
        assert!(records.most_points.is_some());
        assert!(records.top_scorer.is_some());
        assert!(!career.palmares_lines(&world).is_empty());
        assert!(!career.records_lines(&world).is_empty());
    }

    #[test]
    fn career_json_roundtrip_continues_identically() {
        let (mut world, mut career) = career_for_sample();
        career.play_next_round(&mut world, 3).unwrap();
        let text = career.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let mut loaded = Career::from_json(&parsed).unwrap();
        assert_eq!(loaded.team, career.team);
        assert_eq!(loaded.contracts, career.contracts);
        assert_eq!(loaded.status, career.status);
        assert_eq!(loaded.seed, career.seed);
        assert_eq!(loaded.results, career.results);
        assert_eq!(loaded.manager_years, career.manager_years);

        let played = career.play_next_round(&mut world, 4).unwrap();
        let loaded_played = loaded.play_next_round(&mut world, 4).unwrap();
        assert_eq!(played, loaded_played);
    }

    #[test]
    fn career_save_and_load_file() {
        let (mut world, mut career) = career_for_sample();
        career.play_next_round(&mut world, 1).unwrap();
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball-career-test-{}-{}",
            std::process::id(),
            career.season
        ));
        let path = career.save_named(&dir, "Mi Carrera").unwrap();
        assert!(path.exists());
        let loaded = Career::load(&path).unwrap();
        assert_eq!(loaded.team, career.team);
        assert_eq!(loaded.contracts, career.contracts);
        assert_eq!(loaded.round, career.round);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn career_save_pack_roundtrip_keeps_world_and_career() {
        let (mut world, mut career) = career_for_sample();
        career.play_next_round(&mut world, 2).unwrap();
        let pack = CareerSave {
            world: world.clone(),
            career: career.clone(),
        };
        let parsed = rb_core::json::parse(&pack.to_json().to_string_pretty()).unwrap();
        let loaded = CareerSave::from_json(&parsed).unwrap();
        assert_eq!(loaded.career.team, career.team);
        assert_eq!(loaded.career.results, career.results);
        assert_eq!(loaded.career.contracts, career.contracts);
        assert_eq!(loaded.world.teams.len(), world.teams.len());
        assert_eq!(
            loaded.world.team(career.team).unwrap().budget,
            world.team(career.team).unwrap().budget
        );
    }

    #[test]
    fn transfer_window_gates_the_market() {
        let (mut world, mut career) = career_for_sample();
        world.team_mut(career.team).unwrap().budget = 1_000_000;
        assert!(career.salary_budget(&world) > 0);
        assert!(career.financial_balance(&world) > 0);
        let player = career.market_candidates(&world)[0];
        assert!(career.transfer_window().is_open());
        career.round = 10;
        assert!(!career.transfer_window().is_open());
        let error = career.sign_player(&mut world, player).unwrap_err();
        assert!(error.contains("mercado"));
        career.round = 0;
        career.sign_player(&mut world, player).unwrap();
    }

    #[test]
    fn negotiated_transfer_creates_a_clause_and_updates_the_ledger() {
        let (mut world, mut career) = career_for_sample();
        world.team_mut(career.team).unwrap().budget = 1_000_000;
        let target = world
            .players
            .values()
            .find(|player| player.team.is_some() && player.team != Some(career.team))
            .unwrap()
            .id;
        let message = career.negotiate_transfer(&mut world, target).unwrap();
        assert!(message.contains("contraoferta") || message.contains("fichado"));
        if career.market.pending_transfer(target).is_some() {
            career.accept_pending_transfer(&mut world, target).unwrap();
        }
        assert_eq!(world.player(target).unwrap().team, Some(career.team));
        let contract = career.contract_of(target).unwrap();
        assert!(contract.release_clause > 0);
        assert!(career.market.ledger.transfer_spend > 0);
        assert!(world.validate().is_empty());
    }

    #[test]
    fn incoming_offer_accept_and_counter_move_the_player() {
        let (mut world, mut career) = career_for_sample();
        let player = career.squad_players(&world)[0];
        let buyer = world
            .teams
            .values()
            .find(|club| club.id != career.team)
            .unwrap()
            .id;
        world.team_mut(buyer).unwrap().budget = 1_000_000;
        let value = player_value(world.player(player).unwrap());
        career.market.incoming.push(TransferOffer {
            player,
            club: buyer,
            fee: value,
            wage: 100,
            years: 3,
            kind: OfferKind::Transfer,
            status: OfferStatus::Pending,
            counter_fee: 0,
        });
        let index = career.market.incoming.len() - 1;
        let message = career.counter_incoming_offer(&world, index).unwrap();
        assert!(message.contains("mejoró"), "{message}");
        let improved = career.market.incoming[index].fee;
        assert!(improved > value);

        let budget = career.budget(&world);
        career.accept_incoming_offer(&mut world, index).unwrap();
        assert_eq!(world.player(player).unwrap().team, Some(buyer));
        assert!(career.budget(&world) > budget);
        assert_eq!(career.market.incoming[index].status, OfferStatus::Accepted);
        assert!(world.validate().is_empty());
    }

    #[test]
    fn renewal_negotiation_accepts_the_demand() {
        let (mut world, mut career) = career_for_sample();
        world.team_mut(career.team).unwrap().budget = 1_000_000;
        let player = career.squad_players(&world)[0];
        // Un sueldo alto asegura que la oferta supere el pedido.
        career.contracts.set(player, Contract::new(2, 100_000));
        career.negotiate_renewal(&mut world, player).unwrap();
        let contract = career.contract_of(player).unwrap();
        assert!(contract.release_clause > 0);
        assert!(contract.years >= 1);
    }

    #[test]
    fn renewal_counter_can_be_accepted() {
        let (mut world, mut career) = career_for_sample();
        world.team_mut(career.team).unwrap().budget = 1_000_000;
        let player = career.squad_players(&world)[0];
        // Sueldo por debajo del pedido: el jugador contraoferta.
        let demand = career.renewal_demand(&world, player).unwrap();
        career
            .contracts
            .set(player, Contract::new(1, demand.wage * 70 / 100));
        let message = career.negotiate_renewal(&mut world, player).unwrap();
        assert!(
            career.market.pending_renewal(player).is_some(),
            "{message}"
        );
        let counter = career.market.pending_renewal(player).unwrap().demand;
        career.accept_renewal_demand(&mut world, player).unwrap();
        let contract = career.contract_of(player).unwrap();
        assert_eq!(contract.wage, counter.wage);
        assert!(contract.release_clause > 0);
    }

    #[test]
    fn loan_moves_the_player_and_returns_him_next_season() {
        let (mut world, mut career) = career_for_sample();
        world.team_mut(career.team).unwrap().budget = 1_000_000;
        // Un cedido joven y bueno: no lo liberan por veterano ni lo compra el
        // mercado, así el test mide la cesión y no el mercado de la temporada.
        let player = world
            .teams
            .values()
            .filter(|club| club.id != career.team && club.squad.len() >= 18)
            .find_map(|club| {
                let mut squad = club.squad.clone();
                squad.sort_by_key(|id| {
                    std::cmp::Reverse(world.player(*id).map(|p| p.overall()).unwrap_or(0))
                });
                squad
                    .into_iter()
                    .find(|id| world.player(*id).map(|p| p.age <= 27).unwrap_or(false))
            })
            .unwrap();
        let origin = world.player(player).unwrap().team.unwrap();
        // Sin plata en los clubes de IA no hay fichajes ni ventas que se lleven
        // al jugador después de volver.
        for club in world.teams.values_mut() {
            if club.id != career.team {
                club.budget = 0;
            }
        }
        career.request_loan(&mut world, player).unwrap();
        assert_eq!(world.player(player).unwrap().team, Some(career.team));
        assert!(career.market.loans.iter().any(|loan| loan.player == player));

        career.simulate_rest(&mut world, 5).unwrap();
        career.next_season(&mut world).unwrap();
        assert!(career.market.loans.is_empty());
        assert_eq!(
            world.player(player).unwrap().team,
            Some(origin),
            "vuelve a su club de origen"
        );
    }

    #[test]
    fn expiring_contracts_leave_players_free() {
        let (mut world, mut career) = career_for_sample();
        // Un jugador joven: la temporada no lo retira y su contrato vence.
        let player = career
            .squad_players(&world)
            .into_iter()
            .filter(|id| {
                world
                    .player(*id)
                    .map(|footballer| footballer.age + 1 < rb_data::lifecycle::RETIREMENT_AGE)
                    .unwrap_or(false)
            })
            .min_by_key(|id| world.player(*id).map(|footballer| footballer.age).unwrap_or(u8::MAX))
            .expect("el plantel tiene algún jugador joven");
        for squad_player in career.squad_players(&world) {
            career.contracts.set(squad_player, Contract::new(3, 100));
        }
        career.contracts.set(player, Contract::new(1, 100));
        career.simulate_rest(&mut world, 3).unwrap();
        career.next_season(&mut world).unwrap();
        assert_eq!(world.player(player).unwrap().team, None);
    }

    #[test]
    fn salary_cap_blocks_impossible_renewals() {
        let (mut world, mut career) = career_for_sample();
        world.team_mut(career.team).unwrap().budget = 0;
        let player = career.squad_players(&world)[0];
        let demand = ContractDemand {
            wage: 50_000_000,
            years: 3,
            signing_bonus: 0,
            release_clause: 0,
            appearance_bonus: 0,
            goal_bonus: 0,
            win_bonus: 0,
        };
        career
            .market
            .pending_renewals
            .push(PendingRenewal { player, demand, round: 0 });
        let error = career.accept_renewal_demand(&mut world, player).unwrap_err();
        assert!(error.contains("presupuesto salarial"), "{error}");
    }

    #[test]
    fn market_and_appearances_persist_in_the_save() {
        let (world, mut career) = career_for_sample();
        career.appearances.insert(PlayerId(1), 4);
        career.market.pending_transfers.push(PendingTransfer {
            player: PlayerId(2),
            seller: TeamId(3),
            asking: 100,
            counter: 90,
            round: 0,
        });
        let pack = CareerSave {
            world: world.clone(),
            career: career.clone(),
        };
        let json = pack.to_json();
        let loaded = CareerSave::from_json(&json).unwrap();
        assert_eq!(loaded.career.market, career.market);
        assert_eq!(loaded.career.appearances, career.appearances);

        // Un guardado viejo sin mercado ni apariciones se migra con defaults.
        let Json::Obj(fields) = json else {
            panic!("la partida no es un objeto");
        };
        let career_json = fields
            .into_iter()
            .find(|(key, _)| key.as_str() == "career")
            .map(|(_, value)| value)
            .unwrap();
        let Json::Obj(mut career_fields) = career_json else {
            panic!("la carrera no es un objeto");
        };
        career_fields.retain(|(key, _)| key.as_str() != "market" && key.as_str() != "appearances");
        let old = Career::from_json(&Json::Obj(career_fields)).unwrap();
        assert!(old.market.incoming.is_empty());
        assert!(old.appearances.is_empty());
    }

    // -- profundidad de carrera ------------------------------------------

    /// Guardado anterior a la profundidad de carrera: sin los campos nuevos.
    fn career_without_depth_fields(career: &Career) -> Json {
        const NEW_KEYS: [&str; 8] = [
            "training_focus",
            "morale",
            "board_confidence",
            "staff",
            "national_offers",
            "national_team",
            "last_talk",
            "last_talk_round",
        ];
        let Json::Obj(mut fields) = career.to_json() else {
            panic!("la carrera no es un objeto");
        };
        fields.retain(|(key, _)| !NEW_KEYS.contains(&key.as_str()));
        Json::Obj(fields)
    }

    #[test]
    fn old_saves_without_career_depth_fields_use_defaults() {
        let (mut world, career) = career_for_sample();
        let json = career_without_depth_fields(&career);
        let mut old = Career::from_json(&json).unwrap();
        assert_eq!(old.team, career.team);
        assert_eq!(old.training_focus, None);
        assert_eq!(old.morale, 0);
        assert_eq!(old.board_confidence, BOARD_CONFIDENCE_START);
        assert_eq!(old.staff, CoachingStaff::default());
        assert!(old.national_offers.is_empty());
        assert_eq!(old.national_team, None);
        assert_eq!(old.last_talk, None);
        assert_eq!(old.last_talk_round, None);
        // El guardado viejo se puede seguir jugando.
        old.play_next_round(&mut world, 5).unwrap();
        assert_eq!(old.round, 1);
    }

    #[test]
    fn depth_fields_persist_in_the_save() {
        let (mut world, mut career) = career_for_sample();
        career.set_training_focus(Some(TrainingFocus::Youth));
        career.morale = 3;
        career.board_confidence = 67;
        career.staff = CoachingStaff::sample(11, career.team);
        career.staff.matches = 12;
        career.hold_talk(&mut world, TeamTalkTone::Calm, TalkVenue::LockerRoom).unwrap();
        career.reputation = 90;
        career.trophies.push(CareerTrophy {
            season: career.season,
            competition: career.competition,
            name: "Liga".into(),
        });
        career.refresh_national_offers(&world);
        assert!(!career.national_offers.is_empty());

        let loaded = Career::from_json(&career.to_json()).unwrap();
        assert_eq!(loaded.training_focus, career.training_focus);
        assert_eq!(loaded.morale, career.morale);
        assert_eq!(loaded.board_confidence, career.board_confidence);
        assert_eq!(loaded.staff, career.staff);
        assert_eq!(loaded.national_offers, career.national_offers);
        assert_eq!(loaded.last_talk, career.last_talk);
        assert_eq!(loaded.last_talk_round, career.last_talk_round);
    }

    fn attribute_total(
        world: &World,
        squad: &[PlayerId],
        attributes: &[crate::editor::AttributeKind],
    ) -> u32 {
        squad
            .iter()
            .filter_map(|player| world.player(*player))
            .flat_map(|player| {
                attributes
                    .iter()
                    .map(move |attribute| attribute.get(&player.attributes) as u32)
            })
            .sum()
    }

    fn average_condition(world: &World, squad: &[PlayerId]) -> u32 {
        let total: u32 = squad
            .iter()
            .filter_map(|player| world.player(*player))
            .map(|player| player.condition as u32)
            .sum();
        total / squad.len().max(1) as u32
    }

    #[test]
    fn weekly_training_is_deterministic_and_focus_changes_development() {
        let mut world_a = World::sample();
        let mut world_b = world_a.clone();
        let mut world_twin = world_a.clone();
        let team = *world_a.teams.keys().next().unwrap();
        let mut attack = Career::new(&world_a, team, 2017).unwrap();
        let mut defense = Career::new(&world_b, team, 2017).unwrap();
        let mut twin = Career::new(&world_twin, team, 2017).unwrap();
        attack.set_training_focus(Some(TrainingFocus::Attack));
        defense.set_training_focus(Some(TrainingFocus::Defense));
        twin.set_training_focus(Some(TrainingFocus::Attack));

        for round in 0..8u64 {
            attack.play_next_round(&mut world_a, 100 + round).unwrap();
            defense.play_next_round(&mut world_b, 100 + round).unwrap();
            twin.play_next_round(&mut world_twin, 100 + round).unwrap();
        }

        // Misma semilla y mismo enfoque => mismo desarrollo, exactamente.
        assert_eq!(
            attack.to_json().to_string_pretty(),
            twin.to_json().to_string_pretty(),
            "el entrenamiento tiene que ser determinista"
        );

        let squad = attack.squad_players(&world_a);
        let attack_attributes = TrainingFocus::Attack.attributes();
        let defense_attributes = TrainingFocus::Defense.attributes();
        let attack_sum_a = attribute_total(&world_a, &squad, attack_attributes);
        let attack_sum_b = attribute_total(&world_b, &squad, attack_attributes);
        let defense_sum_a = attribute_total(&world_a, &squad, defense_attributes);
        let defense_sum_b = attribute_total(&world_b, &squad, defense_attributes);
        assert!(
            attack_sum_a > attack_sum_b,
            "el enfoque de ataque desarrolla más el ataque: {attack_sum_a} vs {attack_sum_b}"
        );
        assert!(
            defense_sum_b > defense_sum_a,
            "el enfoque de defensa desarrolla más la defensa: {defense_sum_b} vs {defense_sum_a}"
        );
        // Atacar cansa; defender mantiene la condición.
        assert!(
            average_condition(&world_a, &squad) < average_condition(&world_b, &squad),
            "el enfoque de ataque baja la condición"
        );
    }

    // -- entrenamiento individual ----------------------------------------

    /// Jugador joven con margen de potencial y un atributo objetivo bajo.
    fn training_candidate(career: &Career, world: &World) -> (PlayerId, AttributeKind) {
        let squad = career.squad_players(world);
        let player = squad
            .iter()
            .copied()
            .find(|player| {
                world
                    .player(*player)
                    .map(|footballer| {
                        footballer.overall() < career.potential_of(*player).unwrap_or(99)
                            && footballer.attributes.finishing < 90
                    })
                    .unwrap_or(false)
            })
            .unwrap_or(squad[0]);
        (player, AttributeKind::Finishing)
    }

    #[test]
    fn individual_plan_develops_target_attribute_more_than_team_focus_alone() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut planned_world = world.clone();
        let mut unplanned_world = world.clone();
        let mut planned = Career::new(&world, team, 4242).unwrap();
        let mut unplanned = Career::new(&world, team, 4242).unwrap();
        // Enfoque físico: el desarrollo del equipo no toca la definición.
        planned.set_training_focus(Some(TrainingFocus::Physical));
        unplanned.set_training_focus(Some(TrainingFocus::Physical));
        let (player, ability) = training_candidate(&planned, &world);
        planned
            .assign_individual_training(player, IndividualFocus::Finishing, TrainingIntensity::Hard)
            .unwrap();
        planned.individual_training.plan_mut(player).unwrap().ability = ability;
        let start = ability.get(&world.player(player).unwrap().attributes);
        for round in 0..8u64 {
            planned.play_next_round(&mut planned_world, 900 + round).unwrap();
            unplanned
                .play_next_round(&mut unplanned_world, 900 + round)
                .unwrap();
        }
        let planned_value = ability.get(&planned_world.player(player).unwrap().attributes);
        let unplanned_value = ability.get(&unplanned_world.player(player).unwrap().attributes);
        assert!(
            planned_value > unplanned_value,
            "el plan tiene que subir más el atributo objetivo: {planned_value} vs {unplanned_value} (arrancó {start})"
        );
    }

    #[test]
    fn hard_individual_plan_fatigues_more_than_light() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut hard_world = world.clone();
        let mut light_world = world.clone();
        let mut hard = Career::new(&world, team, 808).unwrap();
        let mut light = Career::new(&world, team, 808).unwrap();
        hard.set_training_focus(Some(TrainingFocus::Physical));
        light.set_training_focus(Some(TrainingFocus::Physical));
        let player = hard.squad_players(&world)[0];
        hard.assign_individual_training(player, IndividualFocus::Pace, TrainingIntensity::Hard)
            .unwrap();
        light
            .assign_individual_training(player, IndividualFocus::Pace, TrainingIntensity::Light)
            .unwrap();
        for round in 0..5u64 {
            hard.play_next_round(&mut hard_world, 400 + round).unwrap();
            light.play_next_round(&mut light_world, 400 + round).unwrap();
        }
        let hard_condition = hard_world.player(player).unwrap().condition;
        let light_condition = light_world.player(player).unwrap().condition;
        assert!(
            hard_condition < light_condition,
            "la intensidad alta cansa más: {hard_condition} vs {light_condition}"
        );
    }

    #[test]
    fn cancelled_individual_plan_does_not_apply() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut cancelled_world = world.clone();
        let mut control_world = world.clone();
        let mut cancelled = Career::new(&world, team, 55).unwrap();
        let mut control = Career::new(&world, team, 55).unwrap();
        cancelled.set_training_focus(Some(TrainingFocus::Physical));
        control.set_training_focus(Some(TrainingFocus::Physical));
        let player = cancelled.squad_players(&world)[0];
        cancelled
            .assign_individual_training(player, IndividualFocus::Pace, TrainingIntensity::Hard)
            .unwrap();
        assert!(cancelled.cancel_individual_training(player));
        assert!(cancelled.individual_training.plan(player).is_none());
        for round in 0..4u64 {
            cancelled
                .play_next_round(&mut cancelled_world, 120 + round)
                .unwrap();
            control
                .play_next_round(&mut control_world, 120 + round)
                .unwrap();
        }
        assert_eq!(
            cancelled.to_json().to_string_pretty(),
            control.to_json().to_string_pretty(),
            "un plan cancelado no deja rastro"
        );
    }

    #[test]
    fn individual_training_is_deterministic() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let mut world_a = world.clone();
        let mut world_b = world.clone();
        let mut career_a = Career::new(&world, team, 321).unwrap();
        let mut career_b = Career::new(&world, team, 321).unwrap();
        let player = career_a.squad_players(&world)[0];
        for career in [&mut career_a, &mut career_b] {
            career
                .assign_individual_training(
                    player,
                    IndividualFocus::Passing,
                    TrainingIntensity::Normal,
                )
                .unwrap();
        }
        for round in 0..5u64 {
            career_a.play_next_round(&mut world_a, 700 + round).unwrap();
            career_b.play_next_round(&mut world_b, 700 + round).unwrap();
        }
        assert_eq!(
            career_a.to_json().to_string_pretty(),
            career_b.to_json().to_string_pretty()
        );
        assert_eq!(
            world_a.player(player).unwrap().attributes,
            world_b.player(player).unwrap().attributes
        );
    }

    #[test]
    fn individual_training_slots_are_limited_in_career() {
        let (world, mut career) = career_for_sample();
        let squad = career.squad_players(&world);
        assert!(squad.len() > INDIVIDUAL_TRAINING_SLOTS);
        for player in squad.iter().take(INDIVIDUAL_TRAINING_SLOTS) {
            career
                .assign_individual_training(
                    *player,
                    IndividualFocus::Passing,
                    TrainingIntensity::Normal,
                )
                .unwrap();
        }
        let error = career
            .assign_individual_training(
                squad[INDIVIDUAL_TRAINING_SLOTS],
                IndividualFocus::Pace,
                TrainingIntensity::Hard,
            )
            .unwrap_err();
        assert!(error.contains("cupo"), "{error}");
        assert_eq!(
            career.individual_training.active_count(),
            INDIVIDUAL_TRAINING_SLOTS
        );
    }

    #[test]
    fn individual_training_persists_and_old_saves_default_to_empty() {
        let (world, mut career) = career_for_sample();
        let player = career.squad_players(&world)[0];
        career
            .assign_individual_training(
                player,
                IndividualFocus::Technique,
                TrainingIntensity::Hard,
            )
            .unwrap();
        let loaded = Career::from_json(&career.to_json()).unwrap();
        assert_eq!(loaded.individual_training, career.individual_training);
        assert_eq!(
            loaded.individual_training.plan(player).unwrap().focus,
            IndividualFocus::Technique
        );

        // Guardado viejo sin el campo: arranca sin planes y se puede jugar.
        let Json::Obj(mut fields) = career.to_json() else {
            panic!("la carrera no es un objeto");
        };
        fields.retain(|(key, _)| key.as_str() != "individual_training");
        let mut old = Career::from_json(&Json::Obj(fields)).unwrap();
        assert!(old.individual_training.is_empty());
        old.play_next_round(&mut world.clone(), 3).unwrap();
    }

    #[test]
    fn career_save_keeps_individual_training_plans() {
        let (world, mut career) = career_for_sample();
        let player = career.squad_players(&world)[0];
        career
            .assign_individual_training(player, IndividualFocus::Pace, TrainingIntensity::Normal)
            .unwrap();
        let pack = CareerSave {
            world: world.clone(),
            career,
        };
        let loaded = CareerSave::from_json(&pack.to_json()).unwrap();
        assert_eq!(
            loaded.career.individual_training,
            pack.career.individual_training
        );
        assert!(loaded.career.individual_training.plan(player).is_some());
    }

    #[test]
    fn board_confidence_reacts_to_results() {
        let (mut world, mut career) = career_for_sample();
        let start = career.board_confidence;
        let (competition, index, scheduled) = career.next_match_fixture().unwrap();
        let team_home = scheduled.home == career.team;
        let win = MatchResult::new(if team_home { 4 } else { 0 }, if team_home { 0 } else { 4 });
        career
            .play_next_round_with_plans_and_result(
                &mut world,
                31,
                &GamePlanBook::new(),
                CoachSettings::default(),
                Some((competition, index, win)),
            )
            .unwrap();
        assert!(
            career.board_confidence > start,
            "una goleada tiene que subir la confianza: {start} -> {}",
            career.board_confidence
        );
        assert_ne!(career.board_confidence_label(), "crítica");

        let (mut world, mut career) = career_for_sample();
        let start = career.board_confidence;
        let (competition, index, scheduled) = career.next_match_fixture().unwrap();
        let team_home = scheduled.home == career.team;
        let loss = MatchResult::new(if team_home { 0 } else { 4 }, if team_home { 4 } else { 0 });
        career
            .play_next_round_with_plans_and_result(
                &mut world,
                31,
                &GamePlanBook::new(),
                CoachSettings::default(),
                Some((competition, index, loss)),
            )
            .unwrap();
        assert!(
            career.board_confidence < start,
            "una derrota tiene que bajar la confianza: {start} -> {}",
            career.board_confidence
        );
    }

    #[test]
    fn team_talk_is_once_per_round_and_moves_form_morale_and_board() {
        let (mut world, mut career) = career_for_sample();
        let form_before: i32 = career
            .squad_players(&world)
            .iter()
            .filter_map(|player| world.player(*player))
            .map(|player| player.form as i32)
            .sum();
        let morale_before = career.morale;
        let outcome = career
            .hold_talk(&mut world, TeamTalkTone::Motivate, TalkVenue::LockerRoom)
            .unwrap();
        assert_eq!(outcome.mood, MatchMood::Draw);
        assert!(career.morale > morale_before);
        let form_after: i32 = career
            .squad_players(&world)
            .iter()
            .filter_map(|player| world.player(*player))
            .map(|player| player.form as i32)
            .sum();
        assert!(form_after > form_before, "la charla mueve la forma");
        // Una por jornada.
        assert!(career
            .hold_talk(&mut world, TeamTalkTone::Praise, TalkVenue::LockerRoom)
            .is_err());

        // Nueva jornada: exigir en la prensa suma a la dirigencia.
        career.play_next_round(&mut world, 3).unwrap();
        let board_before = career.board_confidence;
        career
            .hold_talk(&mut world, TeamTalkTone::Demand, TalkVenue::PressRoom)
            .unwrap();
        assert!(career.board_confidence > board_before);
        assert!(career.week_lines(&world).iter().any(|line| line.contains("Charla")));
    }

    #[test]
    fn staff_familiarity_grows_and_drops_when_changing_club() {
        let (mut world, mut career) = career_for_sample();
        let start = career.staff.familiarity();
        career.play_next_round(&mut world, 5).unwrap();
        assert_eq!(career.staff.matches, 1);
        for round in 0..4u64 {
            career.play_next_round(&mut world, 6 + round).unwrap();
        }
        let grown = career.staff.familiarity();
        assert!(grown > start, "{start} -> {grown}");
        assert_eq!(career.staff.club, Some(career.team));

        // Cambio de club: la familiaridad cae.
        let rival = world
            .teams
            .values()
            .find(|club| club.id != career.team)
            .unwrap()
            .id;
        let competition = career.competition;
        career.round = 0;
        career.results.clear();
        career.job_offers.push(JobOffer {
            club: rival,
            competition,
            wage: 600,
            years: 2,
            prestige: 75,
        });
        let message = career.accept_job_offer(&mut world, 0).unwrap();
        assert!(career.staff.familiarity() < grown);
        assert_eq!(career.staff.club, Some(rival));
        assert!(message.contains("familiaridad"));
        assert!(!career.staff_lines().is_empty());
    }

    #[test]
    fn national_offers_need_reputation_and_achievements() {
        let (mut world, mut career) = career_for_sample();
        career.reputation = 20;
        career.trophies.clear();
        career.history.clear();
        assert_eq!(career.refresh_national_offers(&world), 0);
        assert!(career.national_offers.is_empty());

        career.reputation = 90;
        career.trophies.push(CareerTrophy {
            season: career.season,
            competition: career.competition,
            name: "Liga".into(),
        });
        assert!(career.refresh_national_offers(&world) > 0);
        let offer = career.national_offers[0].clone();
        let message = career.accept_national_offer(&mut world, 0).unwrap();
        assert!(message.contains(&offer.country));
        assert_eq!(career.national_team, Some(offer.team));
        assert!(career.national_offers.is_empty());
        // Aceptar la oferta deja la convocatoria armada.
        let squad = world.national_squad(offer.team).expect("convocatoria");
        assert!(!squad.is_empty());
        assert!(squad.is_ready(&world));
        // Con una selección ya dirigida no hay ofertas nuevas.
        assert_eq!(career.refresh_national_offers(&world), 0);
        assert!(!career.national_offer_lines(&world).is_empty());
    }
}
