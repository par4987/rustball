//! Máquina de estados de pantallas, modos offline y flujos del editor.
//!
//! La UI es pura lógica: los menús se describen con [`MenuItem`] y cada acción
//! se resuelve en [`AppState::activate`]. Un frontend de consola o de ventana
//! solo tiene que mostrar la vista y enviar acciones: nada de esto depende del
//! renderer.

use std::path::PathBuf;

use rb_data::{CompetitionId, CompetitionKind, CompetitionRules, PlayerId, TeamId, World};

use crate::academy::{AcademyField, AcademyResult, AcademySetup};
use crate::career::{Career, CareerSave};
use crate::career_events::{
    IndividualFocus, TrainingIntensity, TalkVenue, TeamTalkTone, INDIVIDUAL_TRAINING_SLOTS,
    TEAM_TALK_TONES,
};
use crate::coach::{CoachMode, CoachSettings};
use crate::competition_editor::{CustomCompetitionDraft, CustomField, CUSTOM_FIELDS};
use crate::competition_mode::{play_competition, CompetitionOutcome};
use crate::edit_fields::{
    apply_attribute, attribute_current, CompetitionField, CompetitionRuleField, PlayerField,
    TeamField, COMPETITION_FIELDS, COMPETITION_RULE_FIELDS, PLAYER_FIELDS, TEAM_FIELDS,
};
use crate::editor::{AttributeKind, Editor, ATTRIBUTES};
use crate::fields::ValueKind;
use crate::gameplan::GamePlanBook;
use crate::legend::{self, LegendCareer, LegendField, LegendSetup, LEGEND_FIELDS};
use crate::lineup::{player_by_number, Lineup, LineupBook};
use crate::match_mode::{simulate_match_with_format, MatchReport};
use crate::multiplayer::MultiplayerSetup;
use crate::picker::{self, PickerFilter, PickerScope, PickerSort, PickerStage, TeamPickerPath};
use crate::party::{PartyRule, PartyState};
use crate::profile::LocalProfile;
use crate::save::{self, SaveSlot};
use crate::scenarios::ScenarioBrowser;
use crate::settings::{SettingsField, SETTINGS_FIELDS};
use crate::training::{TrainingDrill, TrainingSession, TRAINING_DRILLS};
use crate::view::{self, ScreenView};

// ---------------------------------------------------------------------------
// Pantallas y modos
// ---------------------------------------------------------------------------

/// Modo offline actual (agrupa pantallas para mostrar contexto).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Menu,
    Profile,
    Friendly,
    Competition,
    Career,
    Legend,
    Training,
    Editor,
    Settings,
    SaveLoad,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Menu => "Menú",
            Mode::Profile => "Progreso",
            Mode::Friendly => "Amistoso",
            Mode::Competition => "Competición",
            Mode::Career => "Carrera",
            Mode::Legend => "Ser leyenda",
            Mode::Training => "Entrenamiento",
            Mode::Editor => "Editor",
            Mode::Settings => "Ajustes",
            Mode::SaveLoad => "Guardar / Cargar",
        }
    }
}

/// Pantalla visible. Es `Copy` a propósito: el historial de navegación guarda
/// copias y el contexto de cada pantalla vive en [`AppState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    MainMenu,
    /// Perfil local único de progreso: medallas, récords y estadísticas.
    Profile,
    FriendlySetup,
    /// Asignación de controles por ranura del partido multijugador.
    ControlsSetup,
    /// Reglas party del amistoso: serie, sorteo y reglas de casa.
    PartyRules,
    MatchResult,
    CompetitionMenu,
    CompetitionDetail,
    CompetitionTeams,
    CompetitionRules,
    CompetitionResult,
    CustomCompetitionEditor,
    CareerSetup,
    CareerHub,
    CareerTable,
    CareerMarket,
    CareerSquad,
    CareerContracts,
    CareerHistory,
    CareerJobs,
    CareerAcademy,
    /// Semana de trabajo: entrenamiento, charla, cuerpo técnico y selecciones.
    CareerWeek,
    /// Entrenamiento individual: planes por jugador, foco e intensidad.
    CareerTraining,
    /// Convocatoria de la selección dirigida (estilo PES).
    CareerNational,
    LegendSetup,
    LegendHub,
    LegendStats,
    LegendMarket,
    TrainingMenu,
    TrainingSession,
    /// Academia: elegir ejercicio, dificultad y duración.
    AcademySetup,
    /// Academia: sesión en curso.
    AcademySession,
    /// Academia: resultado con medalla y estrellas.
    AcademyResult,
    /// Catálogo de escenarios de práctica.
    ScenarioCatalog,
    /// Detalle de un escenario: objetivos, estrellas y código.
    ScenarioDetail,
    /// Escenario en curso.
    ScenarioMatch,
    /// Resultado de un escenario.
    ScenarioResult,
    /// Draft: configuración del pool, rondas y formación.
    DraftSetup,
    /// Draft: tablero de elección con la IA.
    DraftBoard,
    /// Draft: torneo posterior (final o mini torneo).
    DraftTournament,
    /// Escalera: división, calendario de la temporada e historial.
    LadderHub,
    /// Torneo local: configuración de humanos y equipos.
    LocalSetup,
    /// Torneo local: tabla, llaves y partidos.
    LocalTable,
    EditorMenu,
    TeamList,
    TeamEditor,
    TeamSquad,
    PlayerList,
    PlayerEditor,
    PlayerAttributes,
    CompetitionEditor,
    Settings,
    SaveLoad,
    TeamPicker,
    PlayerPicker,
}

impl Screen {
    pub fn title(self) -> &'static str {
        match self {
            Screen::MainMenu => "Rustball · Menú principal",
            Screen::Profile => "Progreso · Perfil local",
            Screen::FriendlySetup => "Amistoso",
            Screen::ControlsSetup => "Amistoso · Controles",
            Screen::PartyRules => "Amistoso · Reglas party",
            Screen::MatchResult => "Resultado del partido",
            Screen::CompetitionMenu => "Competiciones",
            Screen::CompetitionDetail => "Detalle de competición",
            Screen::CompetitionTeams => "Equipos de la competición",
            Screen::CompetitionRules => "Reglas y formato",
            Screen::CompetitionResult => "Resultado de la competición",
            Screen::CustomCompetitionEditor => "Crear competición personalizada",
            Screen::CareerSetup => "Carrera · Elegir equipo",
            Screen::CareerHub => "Carrera",
            Screen::CareerTable => "Carrera · Tabla de posiciones",
            Screen::CareerMarket => "Carrera · Mercado de fichajes",
            Screen::CareerSquad => "Carrera · Plantel",
            Screen::CareerContracts => "Carrera · Contratos y salarios",
            Screen::CareerHistory => "Carrera · Historial y palmarés",
            Screen::CareerJobs => "Carrera · Ofertas de trabajo",
            Screen::CareerAcademy => "Carrera · Cantera y desarrollo",
            Screen::CareerWeek => "Carrera · Semana de trabajo",
            Screen::CareerTraining => "Carrera · Entrenamiento individual",
            Screen::CareerNational => "Carrera · Selección nacional",
            Screen::LegendSetup => "Ser leyenda · Crear jugador",
            Screen::LegendHub => "Ser leyenda",
            Screen::LegendStats => "Ser leyenda · Estadísticas",
            Screen::LegendMarket => "Ser leyenda · Mercado de pases",
            Screen::TrainingMenu => "Entrenamiento",
            Screen::TrainingSession => "Entrenamiento · Sesión",
            Screen::AcademySetup => "Academia · Configurar",
            Screen::AcademySession => "Academia · Sesión",
            Screen::AcademyResult => "Academia · Resultado",
            Screen::ScenarioCatalog => "Escenarios",
            Screen::ScenarioDetail => "Escenario · Detalle",
            Screen::ScenarioMatch => "Escenario · Partido",
            Screen::ScenarioResult => "Escenario · Resultado",
            Screen::DraftSetup => "Draft · Configurar",
            Screen::DraftBoard => "Draft · Tablero",
            Screen::DraftTournament => "Draft · Torneo",
            Screen::LadderHub => "Escalera",
            Screen::LocalSetup => "Torneo local · Configurar",
            Screen::LocalTable => "Torneo local · Tabla",
            Screen::EditorMenu => "Editor",
            Screen::TeamList => "Editor · Equipos",
            Screen::TeamEditor => "Editor · Equipo",
            Screen::TeamSquad => "Editor · Plantilla",
            Screen::PlayerList => "Editor · Jugadores",
            Screen::PlayerEditor => "Editor · Jugador",
            Screen::PlayerAttributes => "Editor · Atributos",
            Screen::CompetitionEditor => "Editor · Competiciones",
            Screen::Settings => "Ajustes",
            Screen::SaveLoad => "Guardar / Cargar",
            Screen::TeamPicker => "Elegir equipo",
            Screen::PlayerPicker => "Elegir jugador",
        }
    }

    pub fn mode(self) -> Mode {
        match self {
            Screen::MainMenu => Mode::Menu,
            Screen::Profile => Mode::Profile,
            Screen::FriendlySetup
            | Screen::ControlsSetup
            | Screen::PartyRules
            | Screen::MatchResult => Mode::Friendly,
            Screen::CompetitionMenu
            | Screen::CompetitionDetail
            | Screen::CompetitionTeams
            | Screen::CompetitionRules
            | Screen::CompetitionResult
            | Screen::CustomCompetitionEditor => Mode::Competition,
            Screen::CareerSetup
            | Screen::CareerHub
            | Screen::CareerTable
            | Screen::CareerMarket
            | Screen::CareerSquad
            | Screen::CareerContracts
            | Screen::CareerHistory
            | Screen::CareerJobs
            | Screen::CareerAcademy
            | Screen::CareerWeek
            | Screen::CareerTraining
            | Screen::CareerNational => Mode::Career,
            Screen::LegendSetup
            | Screen::LegendHub
            | Screen::LegendStats
            | Screen::LegendMarket => Mode::Legend,
            Screen::TrainingMenu
            | Screen::TrainingSession
            | Screen::AcademySetup
            | Screen::AcademySession
            | Screen::AcademyResult => Mode::Training,
            Screen::ScenarioCatalog
            | Screen::ScenarioDetail
            | Screen::ScenarioMatch
            | Screen::ScenarioResult
            | Screen::DraftSetup
            | Screen::DraftBoard
            | Screen::DraftTournament
            | Screen::LadderHub
            | Screen::LocalSetup
            | Screen::LocalTable => Mode::Competition,
            Screen::EditorMenu
            | Screen::TeamList
            | Screen::TeamEditor
            | Screen::TeamSquad
            | Screen::PlayerList
            | Screen::PlayerEditor
            | Screen::PlayerAttributes
            | Screen::CompetitionEditor
            | Screen::TeamPicker
            | Screen::PlayerPicker => Mode::Editor,
            Screen::Settings => Mode::Settings,
            Screen::SaveLoad => Mode::SaveLoad,
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Screen::MainMenu => "Elegí un modo offline para empezar.",
            Screen::Profile => {
                "Medallas por actividad, récords y estadísticas acumuladas de este perfil."
            }
            Screen::FriendlySetup => "Elegí dos equipos, ajustá la formación y jugá un amistoso.",
            Screen::ControlsSetup => {
                "Elegí el modo y qué dispositivo controla cada ranura humana (hasta 4)."
            }
            Screen::PartyRules => {
                "Serie, equipos al azar y reglas de casa del amistoso: cada fila se rota al activarla."
            }
            Screen::MatchResult => "Resumen del último partido simulado.",
            Screen::CompetitionMenu => "Ligas, copas y competiciones personalizadas.",
            Screen::CompetitionDetail => "Equipos, reglas y simulación de la competición.",
            Screen::CompetitionTeams => "Agregá o quitá equipos de la competición.",
            Screen::CompetitionRules => "Reglas del partido y formato de la competición.",
            Screen::CompetitionResult => "Campeón y tabla final de la competición jugada.",
            Screen::CustomCompetitionEditor => "Definí formato, equipos y reglas a medida.",
            Screen::CareerSetup => "Elegí el club con el que vas a jugar la carrera.",
            Screen::CareerHub => "Avanzá la temporada, mirá la tabla o fichá jugadores.",
            Screen::CareerTable => "Posiciones de la temporada en curso.",
            Screen::CareerMarket => "Jugadores disponibles según tu presupuesto.",
            Screen::CareerSquad => "Tu plantel: vendé jugadores para liberar presupuesto.",
            Screen::CareerContracts => "Contratos, años restantes y sueldos del plantel.",
            Screen::CareerHistory => "Títulos, campeones por temporada y récords.",
            Screen::CareerJobs => "Ofertas para cambiar de club en la pretemporada.",
            Screen::CareerAcademy => "Juveniles de la última camada, promociones y retiros.",
            Screen::CareerWeek => {
                "Entrenamiento semanal, charla de equipo, cuerpo técnico y selecciones."
            }
            Screen::CareerTraining => {
                "Planes individuales por jugador: foco, habilidad objetivo e intensidad (cupos limitados)."
            }
            Screen::CareerNational => {
                "Convocatoria de la selección: armá la lista, alineación y confirmá antes del partido."
            }
            Screen::LegendSetup => "Creá tu jugador, elegí posición, edad y club inicial.",
            Screen::LegendHub => "Jugá temporadas, mirá estadísticas, mercado y retirate.",
            Screen::LegendStats => "Atributos, historial, selección y resumen de carrera.",
            Screen::LegendMarket => "Ofertas de clubes para la próxima temporada.",
            Screen::TrainingMenu => "Elegí jugador y ejercicio para practicar.",
            Screen::TrainingSession => "Cada intento suma puntos según la habilidad.",
            Screen::AcademySetup => {
                "Elegí ejercicio, dificultad y duración; la arena libre no tiene reloj."
            }
            Screen::AcademySession => {
                "Jugá la sesión: cada acierto suma puntos y al final se otorga la medalla."
            }
            Screen::AcademyResult => "Medalla, estrellas y récord guardado en tu perfil.",
            Screen::ScenarioCatalog => "Desafíos de práctica con objetivo y estrellas.",
            Screen::ScenarioDetail => {
                "Objetivo, estrellas y código compartible del escenario elegido."
            }
            Screen::ScenarioMatch => "Escenario en curso: simulación configurada desde el inicio.",
            Screen::ScenarioResult => "Estrellas conseguidas y récord del escenario.",
            Screen::DraftSetup => {
                "Filtrá el pool y elegí la formación; después se juega el tablero contra la IA."
            }
            Screen::DraftBoard => {
                "Turno de elección: cada pick arma tu once; la IA responde y al final se juega el torneo."
            }
            Screen::DraftTournament => "Llave del torneo posterior al draft: juga o simulá las series.",
            Screen::LadderHub => {
                "Jugá los partidos de la temporada: con buenos puntos ascendés y con pocos descendés."
            }
            Screen::LocalSetup => {
                "Armá un torneo local de 2 a 4 humanos con sus equipos, formato y partidos por cruce."
            }
            Screen::LocalTable => {
                "Tabla y llaves del torneo: jugá los partidos pendientes y mirá al campeón."
            }
            Screen::EditorMenu => "Editá equipos, jugadores, competiciones y reglas.",
            Screen::TeamList => "Creá un equipo o elegí uno para editar.",
            Screen::TeamEditor => "Datos, colores, táctica y plantilla del equipo.",
            Screen::TeamSquad => "Jugadores del equipo: editá, fichá o creá.",
            Screen::PlayerList => "Todos los jugadores del mundo.",
            Screen::PlayerEditor => "Datos del jugador, atributos y equipo.",
            Screen::PlayerAttributes => "Los 14 atributos editables (1..99).",
            Screen::CompetitionEditor => "Creá competiciones o editá las existentes.",
            Screen::Settings => "Preferencias generales del juego.",
            Screen::SaveLoad => "Guardá o cargá partidas del directorio saves/.",
            Screen::TeamPicker => "Elegí país, división y equipo (estilo PES); las selecciones van aparte.",
            Screen::PlayerPicker => "Elegí un jugador de la lista.",
        }
    }
}

/// Todas las pantallas (para tests y para el mapa de navegación de la ventana).
pub const ALL_SCREENS: [Screen; 55] = [
    Screen::MainMenu,
    Screen::Profile,
    Screen::FriendlySetup,
    Screen::ControlsSetup,
    Screen::PartyRules,
    Screen::MatchResult,
    Screen::CompetitionMenu,
    Screen::CompetitionDetail,
    Screen::CompetitionTeams,
    Screen::CompetitionRules,
    Screen::CompetitionResult,
    Screen::CustomCompetitionEditor,
    Screen::CareerSetup,
    Screen::CareerHub,
    Screen::CareerTable,
    Screen::CareerMarket,
    Screen::CareerSquad,
    Screen::CareerContracts,
    Screen::CareerHistory,
    Screen::CareerJobs,
    Screen::CareerAcademy,
    Screen::CareerWeek,
    Screen::CareerTraining,
    Screen::CareerNational,
    Screen::LegendSetup,
    Screen::LegendHub,
    Screen::LegendStats,
    Screen::LegendMarket,
    Screen::TrainingMenu,
    Screen::TrainingSession,
    Screen::AcademySetup,
    Screen::AcademySession,
    Screen::AcademyResult,
    Screen::ScenarioCatalog,
    Screen::ScenarioDetail,
    Screen::ScenarioMatch,
    Screen::ScenarioResult,
    Screen::DraftSetup,
    Screen::DraftBoard,
    Screen::DraftTournament,
    Screen::LadderHub,
    Screen::LocalSetup,
    Screen::LocalTable,
    Screen::EditorMenu,
    Screen::TeamList,
    Screen::TeamEditor,
    Screen::TeamSquad,
    Screen::PlayerList,
    Screen::PlayerEditor,
    Screen::PlayerAttributes,
    Screen::CompetitionEditor,
    Screen::Settings,
    Screen::SaveLoad,
    Screen::TeamPicker,
    Screen::PlayerPicker,
];

// ---------------------------------------------------------------------------
// Acciones
// ---------------------------------------------------------------------------

/// Contexto de los selectores de equipo/jugador.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickTarget {
    #[default]
    None,
    FriendlyHome,
    FriendlyAway,
    CareerTeam,
    LegendClub,
    CompetitionTeam(CompetitionId),
    CustomTeam,
    PlayerTeam(PlayerId),
    SignFreeAgentToTeam(TeamId),
    TrainingPlayer,
    /// Elige un jugador del plantel para asignarle un plan individual.
    CareerTrainingPlayer,
    /// Convoca un jugador a la selección `TeamId` (pool de elegibles).
    CallUpNational(TeamId),
    /// Equipo del humano `index` del torneo local.
    LocalTeam(usize),
}

impl PickTarget {
    pub fn label(self) -> &'static str {
        match self {
            PickTarget::None => "Selección",
            PickTarget::FriendlyHome => "Elegir local del amistoso",
            PickTarget::FriendlyAway => "Elegir visitante del amistoso",
            PickTarget::CareerTeam => "Elegir equipo de la carrera",
            PickTarget::LegendClub => "Elegir club de la leyenda",
            PickTarget::CompetitionTeam(_) => "Agregar equipo a la competición",
            PickTarget::CustomTeam => "Agregar o quitar equipos",
            PickTarget::PlayerTeam(_) => "Transferir jugador",
            PickTarget::SignFreeAgentToTeam(_) => "Fichar agente libre",
            PickTarget::TrainingPlayer => "Elegir jugador para entrenar",
            PickTarget::CareerTrainingPlayer => "Elegir jugador para el plan individual",
            PickTarget::CallUpNational(_) => "Convocar jugador a la selección",
            PickTarget::LocalTeam(_) => "Elegir equipo del humano",
        }
    }
}

/// Objetivo de un campo que se está editando con texto.
#[derive(Debug, Clone, PartialEq)]
pub enum PromptTarget {
    Team(TeamId, TeamField),
    Player(PlayerId, PlayerField),
    PlayerAttribute(PlayerId, AttributeKind),
    Competition(CompetitionId, CompetitionField),
    CompetitionRule(CompetitionId, CompetitionRuleField),
    Custom(CustomField),
    Settings(SettingsField),
    NewTeam,
    NewPlayer { team: Option<TeamId> },
    Legend(LegendField),
    LegendSave,
    CareerSave,
    Save,
    /// Texto del filtro de los selectores de equipo/jugador.
    PickerSearch,
    /// Alineación de un equipo: la ventana abre el editor visual y la consola
    /// acepta `auto`, `cap <dorsal>` o una lista de dorsales.
    Lineup(TeamId),
    /// Confirmación del borrado del perfil local (texto «borrar»).
    ProfileReset,
    /// Código compartible de un escenario pegado por el usuario.
    ScenarioCode,
}

impl PromptTarget {
    pub fn label(&self) -> String {
        match self {
            PromptTarget::Team(_, field) => field.label().to_string(),
            PromptTarget::Player(_, field) => field.label().to_string(),
            PromptTarget::PlayerAttribute(_, attribute) => attribute.label().to_string(),
            PromptTarget::Competition(_, field) => field.label().to_string(),
            PromptTarget::CompetitionRule(_, field) => field.label().to_string(),
            PromptTarget::Custom(field) => field.label().to_string(),
            PromptTarget::Settings(field) => field.label().to_string(),
            PromptTarget::NewTeam => "Nombre del equipo nuevo".into(),
            PromptTarget::NewPlayer { .. } => "Nombre del jugador nuevo".into(),
            PromptTarget::Legend(field) => field.label().to_string(),
            PromptTarget::LegendSave => "Nombre de la leyenda guardada".into(),
            PromptTarget::CareerSave => "Nombre de la carrera guardada".into(),
            PromptTarget::PickerSearch => "Buscar en la lista".into(),
            PromptTarget::Save => "Nombre del guardado".into(),
            PromptTarget::Lineup(_) => "Alineación".into(),
            PromptTarget::ProfileReset => "Borrar el progreso local (escribí «borrar»)".into(),
            PromptTarget::ScenarioCode => "Código del escenario (RB1-...)".into(),
        }
    }

    pub fn kind(&self) -> ValueKind {
        match self {
            PromptTarget::Team(_, field) => field.kind(),
            PromptTarget::Player(_, field) => field.kind(),
            PromptTarget::PlayerAttribute(..) => ValueKind::Integer { min: 1, max: 99 },
            PromptTarget::Competition(_, field) => field.kind(),
            PromptTarget::CompetitionRule(_, field) => field.kind(),
            PromptTarget::Custom(field) => field.kind(),
            PromptTarget::Settings(field) => field.kind(),
            PromptTarget::Legend(field) => field.kind(),
            PromptTarget::NewTeam
            | PromptTarget::NewPlayer { .. }
            | PromptTarget::LegendSave
            | PromptTarget::CareerSave
            | PromptTarget::PickerSearch
            | PromptTarget::Lineup(_)
            | PromptTarget::ProfileReset
            | PromptTarget::ScenarioCode
            | PromptTarget::Save => ValueKind::Text,
        }
    }

    pub fn current(&self, world: &World) -> String {
        match self {
            PromptTarget::Team(team, field) => field.current(world, *team),
            PromptTarget::Player(player, field) => field.current(world, *player),
            PromptTarget::PlayerAttribute(player, attribute) => {
                attribute_current(world, *player, *attribute)
            }
            PromptTarget::Competition(competition, field) => field.current(world, *competition),
            PromptTarget::CompetitionRule(competition, field) => field.current(world, *competition),
            PromptTarget::Custom(_) => String::new(),
            PromptTarget::Legend(_) => String::new(),
            PromptTarget::Settings(field) => field.current(&world.settings),
            PromptTarget::NewTeam
            | PromptTarget::NewPlayer { .. }
            | PromptTarget::LegendSave
            | PromptTarget::CareerSave
            | PromptTarget::PickerSearch
            | PromptTarget::Lineup(_)
            | PromptTarget::ProfileReset
            | PromptTarget::ScenarioCode
            | PromptTarget::Save => String::new(),
        }
    }
}

/// Un campo pendiente de que el frontend pida el texto al usuario.
#[derive(Debug, Clone, PartialEq)]
pub struct Prompt {
    pub target: PromptTarget,
    pub label: String,
    pub current: String,
    pub kind: ValueKind,
}

/// Acción asociada a un ítem de menú.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Navigate(Screen),
    Back,
    Home,
    Quit,
    Prompt(PromptTarget),
    Pick(PickTarget),
    OpenTeam(TeamId),
    OpenPlayer(PlayerId),
    OpenCompetition(CompetitionId),
    PickTeam(TeamId),
    PickPlayer(PlayerId),
    /// Entra a un país (o a las selecciones) del selector jerárquico.
    PickerCountry(PickerScope),
    /// Entra a una división del país elegido en el selector jerárquico.
    PickerDivision(String),
    /// Encabezado de grupo de una lista: se muestra pero no se activa ni se
    /// recorre con el cursor.
    Heading,
    Run(Command),
}

/// Comandos que no necesitan entrada de texto adicional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    PlayFriendly,
    /// Rota el formato del amistoso: 11v11 reglamentario ↔ 4v4 reducido.
    CycleFriendlyFormat,
    /// Rota el modo de partido multijugador del amistoso.
    CycleMatchMode,
    /// Rota el dispositivo asignado a una ranura humana.
    CycleSlotDevice(usize),
    /// Abre la configuración de botones del gamepad (la dibuja la ventana).
    OpenPadMapping,
    PlayCompetition(CompetitionId),
    DeleteTeam(TeamId),
    DeletePlayer(PlayerId),
    ReleasePlayer(PlayerId),
    RunTraining(TrainingDrill),
    DeleteCompetition(CompetitionId),
    AddAllTeamsToCompetition(CompetitionId),
    RemoveTeamFromCompetition(CompetitionId, TeamId),
    AddAllTeamsToCustom,
    ClearCustomTeams,
    CommitCustomCompetition,
    NewCustomCompetition,
    NewLeague,
    NewCup,
    StartCareer,
    AdvanceCareerRound,
    SimulateCareerSeason,
    NewCareerSeason,
    SignCareerTarget(PlayerId),
    SellCareerPlayer(PlayerId),
    RenewCareerContract(PlayerId),
    /// Acepta una oferta entrante del mercado (índice en la lista).
    AcceptCareerOffer(usize),
    /// Rechaza una oferta entrante del mercado.
    RejectCareerOffer(usize),
    /// Contraoferta una oferta entrante: el comprador sube o se retira.
    CounterCareerOffer(usize),
    /// Negocia el fichaje de un jugador con su club.
    NegotiateCareerTransfer(PlayerId),
    /// Acepta la contraoferta pendiente por un jugador.
    AcceptCareerTransferCounter(PlayerId),
    /// Pide una cesión de un jugador de otro club.
    RequestCareerLoan(PlayerId),
    /// Negocia la renovación de un contrato.
    NegotiateCareerRenewal(PlayerId),
    /// Acepta el pedido pendiente de renovación.
    AcceptCareerRenewal(PlayerId),
    RenewManagerContract,
    AcceptCareerJob(usize),
    DeclineCareerJobs,
    /// Rota el enfoque de entrenamiento semanal.
    CycleCareerTraining,
    /// Rota el foco del plan individual de un jugador.
    CycleIndividualFocus(PlayerId),
    /// Rota la intensidad del plan individual de un jugador.
    CycleIndividualIntensity(PlayerId),
    /// Rota el atributo objetivo del plan individual de un jugador.
    CycleIndividualAbility(PlayerId),
    /// Cancela el plan individual de un jugador.
    CancelIndividualTraining(PlayerId),
    /// Quita los planes individuales ya completados.
    ClearCompletedIndividualTraining,
    /// Da la charla de la jornada (tono y lugar).
    CareerTalk(TeamTalkTone, TalkVenue),
    /// Acepta una oferta para dirigir una selección.
    AcceptNationalOffer(usize),
    /// Descarta las ofertas de selección.
    DeclineNationalOffers,
    /// Auto-convoca la mejor lista balanceada por línea.
    AutoCallUp(TeamId),
    /// Quita un convocado de la selección y poda su alineación.
    RemoveCallUp(TeamId, PlayerId),
    /// Confirma la convocatoria de la selección.
    ConfirmNationalSquad(TeamId),
    EndCareer,
    StartLegend,
    AdvanceLegendRound,
    SimulateLegendSeason,
    NewLegendSeason,
    AcceptLegendOffer(usize),
    StayLegendClub,
    RenewLegendContract,
    RetireLegend,
    ResetLegend,
    LoadLegend(String),
    LoadCareer(String),
    TrainingAttempt,
    ResetTraining,
    /// Rota un campo de la configuración de academia (`-1` va hacia atrás).
    CycleAcademy(AcademyField, isize),
    /// Arranca la sesión de academia con la configuración elegida.
    StartAcademy,
    /// Termina la sesión y registra el resultado en el perfil.
    FinishAcademy,
    /// Reinicia la sesión actual con la misma semilla.
    RestartAcademy,
    /// Abre el detalle del escenario `index` del catálogo.
    OpenScenario(usize),
    /// Arranca el escenario elegido en un motor de partido.
    PlayScenario,
    /// Simula el escenario en curso y evalúa el resultado.
    SimulateScenario,
    /// Rota una regla party del amistoso.
    CyclePartyRule(PartyRule),
    /// Sortea local y visitante del amistoso.
    RandomizeFriendlyTeams,
    /// Reinicia la serie party en curso.
    ResetPartySeries,
    ValidateWorld,
    LoadSave(String),
    DeleteSave(String),
    RefreshSaves,
    /// Rota el orden del selector: nombre → liga → país → overall.
    CyclePickerSort,
    /// Borra el filtro de texto del selector.
    ClearPickerFilter,
    /// Activa/desactiva el entrenador dinámico del rival en un modo.
    ToggleCoach(CoachMode),
    // -- draft -------------------------------------------------------------
    /// Rota la liga de origen del pool (`-1` va hacia atrás, `1` avanza; el
    /// último paso vuelve a «todo el mundo»).
    DraftCycleCompetition(isize),
    /// Rota el nivel mínimo (`true`) o máximo del pool.
    DraftCycleLevel(bool, isize),
    /// Rota el presupuesto por equipo del draft.
    DraftCycleBudget,
    /// Alterna la formación entre 4-4-2 y 4-3-3.
    DraftCycleFormation,
    /// Alterna quién elige primero: humano o IA.
    DraftToggleHumanFirst,
    /// Arranca un draft nuevo con la configuración elegida.
    DraftStart,
    /// Recupera el draft guardado en disco.
    DraftLoad,
    /// Elige un jugador del pool en el tablero.
    DraftPick(PlayerId),
    /// Elige el mejor candidato que encaje en el once.
    DraftBestPick,
    /// Rota el filtro de puesto del tablero.
    DraftCyclePositionFilter,
    /// Guarda el draft en disco.
    DraftSave,
    /// Arma el torneo posterior: `2` final única, `4` u `8` mini torneo.
    DraftBuildTournament(u8),
    /// Juega la ronda actual del torneo posterior.
    DraftPlayTournament,
    /// Juega el torneo posterior completo.
    DraftSimulateTournament,
    // -- escalera ----------------------------------------------------------
    /// Arranca una escalera nueva.
    LadderStart,
    /// Juega el próximo partido de la temporada.
    LadderPlayNext,
    /// Cierra la temporada y aplica ascenso/descenso.
    LadderCloseSeason,
    /// Guarda la escalera en disco.
    LadderSave,
    /// Recupera la escalera guardada.
    LadderLoad,
    // -- torneo local ------------------------------------------------------
    /// Rota el formato del torneo local.
    LocalCycleFormat,
    /// Suma (`1`) o resta (`-1`) un humano, entre 2 y 4.
    LocalCycleHumans(isize),
    /// Alterna completar la grilla con equipos IA.
    LocalCycleAiFill,
    /// Alterna una rueda o ida y vuelta.
    LocalCycleLegs,
    /// Arranca el torneo local configurado.
    LocalStart,
    /// Juega el próximo partido pendiente.
    LocalPlayNext,
    /// Juega la fecha completa.
    LocalPlayRound,
    /// Guarda el torneo local en disco.
    LocalSave,
    /// Recupera el torneo local guardado.
    LocalLoad,
}

/// Ítem de menú ya resuelto para la pantalla actual.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    pub label: String,
    pub action: Action,
    /// Pista corta opcional que muestra la tarjeta del menú debajo del título.
    /// Si falta, la ventana usa la pista genérica de la acción
    /// (`rb_ui::hub::hint_for_action`).
    pub hint: Option<String>,
}

impl MenuItem {
    pub fn new(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            action,
            hint: None,
        }
    }

    /// Ítem con una pista propia para la tarjeta (por ejemplo, el detalle que
    /// no entra en el título: contrato, monto, club).
    pub fn with_hint(label: impl Into<String>, hint: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            action,
            hint: Some(hint.into()),
        }
    }
}

/// Mensaje breve para el usuario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}

impl Message {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }

    pub fn ok(text: impl Into<String>) -> Self {
        Self::info(text)
    }

    pub fn err(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
        }
    }
}

/// Resultado de activar un ítem.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Redraw,
    Prompt,
    Quit,
}

// ---------------------------------------------------------------------------
// Estado de la aplicación
// ---------------------------------------------------------------------------

/// Estado completo de la interfaz: mundo, pantalla, selección y borradores.
#[derive(Debug)]
pub struct AppState {
    pub world: World,
    pub screen: Screen,
    pub history: Vec<Screen>,
    pub cursor: usize,
    pub message: Option<Message>,
    pub pending_prompt: Option<Prompt>,
    pub selected_team: Option<TeamId>,
    pub selected_player: Option<PlayerId>,
    pub selected_competition: Option<CompetitionId>,
    pub pick_target: PickTarget,
    /// Filtro de texto y orden de los selectores de equipo/jugador.
    pub picker: PickerFilter,
    /// Rama actual del selector jerárquico país -> división -> equipo.
    pub picker_path: TeamPickerPath,
    pub friendly_home: Option<TeamId>,
    pub friendly_away: Option<TeamId>,
    /// Formato del amistoso: 11v11 reglamentario o fútbol reducido (4v4) con
    /// cancha escalada y reglas simplificadas.
    pub friendly_format: rb_sim::MatchFormat,
    /// Draft: configuración, tablero de elección y torneo posterior.
    pub draft: crate::modes::DraftMode,
    /// Escalera: división, temporada en curso e historial.
    pub ladder: crate::modes::LadderMode,
    /// Torneo local de 2 a 4 humanos.
    pub local: crate::modes::LocalMode,
    /// Parte médico en memoria de la competición jugable en ventana: las
    /// lesiones de un partido dejan fuera de los siguientes. Se vacía al
    /// iniciar o terminar la competición y no se guarda (al retomar, vuelve
    /// vacío). Los modos de `rb-ui` (torneo local, escalera y draft) llevan su
    /// propio libro dentro del estado guardado.
    pub tournament_injuries: crate::contracts::InjuryBook,
    /// La ventana debe abrir la configuración de botones del gamepad.
    pub pad_mapping_open: bool,
    /// Modo multijugador local y dispositivos asignados por ranura.
    pub multiplayer: MultiplayerSetup,
    /// Alineaciones elegidas por el usuario (once, banco y capitán).
    pub lineups: LineupBook,
    /// Estrategia guardada por equipo (instrucciones + órdenes individuales).
    /// La carga el frontend desde `saves/gameplans.txt`; la carrera la usa al
    /// jugar cada fecha.
    pub gameplans: GamePlanBook,
    /// Preferencias del entrenador dinámico del rival por modo de juego. El
    /// frontend las persiste con su configuración.
    pub coach: CoachSettings,
    pub career_team: Option<TeamId>,
    pub last_match: Option<MatchReport>,
    pub last_competition: Option<CompetitionOutcome>,
    pub career: Option<Career>,
    pub legend: Option<LegendCareer>,
    pub legend_setup: LegendSetup,
    pub legend_saves: Vec<SaveSlot>,
    pub career_saves: Vec<SaveSlot>,
    pub custom: CustomCompetitionDraft,
    pub training: TrainingSession,
    /// Academia: configuración elegida, sesión en curso y último resultado.
    pub academy: AcademySetup,
    pub academy_session: Option<rb_sim::TrainingAcademy>,
    pub academy_result: Option<AcademyResult>,
    /// Catálogo de escenarios, escenario en curso y resultado.
    pub scenarios: ScenarioBrowser,
    pub scenario_match: Option<crate::scenarios::ScenarioMatch>,
    pub scenario_outcome: Option<rb_sim::ScenarioOutcome>,
    /// Reglas party y serie del amistoso.
    pub party: PartyState,
    pub saves: Vec<SaveSlot>,
    pub save_dir: PathBuf,
    /// Perfil local de progreso (medallas, récords y estadísticas).
    pub profile: LocalProfile,
    /// Hay cambios del perfil sin guardar en disco.
    pub profile_dirty: bool,
    pub quit_requested: bool,
    seed: u64,
    /// Ranura seleccionada en la pantalla de controles multijugador para
    /// cambiar su equipo (Local/Visitante), estilo PES.
    pub controls_selected_slot: Option<usize>,
}

impl AppState {
    pub fn new(world: World) -> Self {
        let mut state = Self {
            world,
            screen: Screen::MainMenu,
            history: Vec::new(),
            cursor: 0,
            message: Some(Message::info("Bienvenido a Rustball · modos offline")),
            pending_prompt: None,
            selected_team: None,
            selected_player: None,
            selected_competition: None,
            pick_target: PickTarget::None,
            picker: PickerFilter::new(),
            picker_path: TeamPickerPath::new(),
            friendly_home: None,
            friendly_away: None,
            friendly_format: rb_sim::MatchFormat::default(),
            draft: crate::modes::DraftMode::new(),
            ladder: crate::modes::LadderMode::new(),
            local: crate::modes::LocalMode::new(),
            tournament_injuries: crate::contracts::InjuryBook::new(),
            pad_mapping_open: false,
            multiplayer: MultiplayerSetup::default(),
            lineups: LineupBook::new(),
            gameplans: GamePlanBook::new(),
            coach: CoachSettings::default(),
            career_team: None,
            last_match: None,
            last_competition: None,
            career: None,
            legend: None,
            legend_setup: LegendSetup::default(),
            legend_saves: Vec::new(),
            career_saves: Vec::new(),
            custom: CustomCompetitionDraft::new(),
            training: TrainingSession::default(),
            academy: AcademySetup::new(),
            academy_session: None,
            academy_result: None,
            scenarios: ScenarioBrowser::new(),
            scenario_match: None,
            scenario_outcome: None,
            party: PartyState::new(),
            saves: Vec::new(),
            save_dir: save::saves_dir(),
            profile: LocalProfile::new(),
            profile_dirty: false,
            quit_requested: false,
            seed: 0x2017_0001,
            controls_selected_slot: None,
        };
        let teams: Vec<TeamId> = state.world.teams.keys().copied().collect();
        state.friendly_home = teams.first().copied();
        state.friendly_away = teams.get(1).copied();
        state.career_team = teams.first().copied();
        state.legend_setup.club = teams.first().copied();
        state.saves = save::list_world_saves(&state.save_dir);
        state.legend_saves = save::list_saves(&legend::legends_dir(&state.save_dir));
        state.career_saves = save::list_saves(&crate::career::careers_dir(&state.save_dir));
        // Los modos nuevos arrancan con una configuración coherente al mundo.
        state.draft.sync_world(&state.world);
        state.local.sync_world(&state.world);
        state
    }

    pub fn sample() -> Self {
        Self::new(World::sample())
    }

    pub fn set_save_dir(&mut self, dir: PathBuf) {
        self.save_dir = dir;
        self.refresh_saves();
    }

    pub fn refresh_saves(&mut self) {
        self.saves = save::list_world_saves(&self.save_dir);
    }

    pub fn refresh_legend_saves(&mut self) {
        self.legend_saves = save::list_saves(&legend::legends_dir(&self.save_dir));
    }

    pub fn refresh_career_saves(&mut self) {
        self.career_saves = save::list_saves(&crate::career::careers_dir(&self.save_dir));
    }

    // -- perfil local ------------------------------------------------------

    /// Carga `saves/profile.json` (tolerante: ausente o corrupto = perfil vacío).
    pub fn load_profile(&mut self) {
        self.profile = LocalProfile::load(&self.save_dir);
        self.profile_dirty = false;
    }

    /// Guarda el perfil en disco y limpia la marca de cambios.
    pub fn save_profile(&mut self) -> Result<PathBuf, String> {
        let result = self.profile.save(&self.save_dir);
        if result.is_ok() {
            self.profile_dirty = false;
        }
        result
    }

    /// Guarda el perfil solo si hubo cambios (los frontends lo llaman al cerrar
    /// y después de cada actividad).
    pub fn flush_profile(&mut self) {
        if self.profile_dirty {
            let _ = self.save_profile();
        }
    }

    /// Marca el perfil como modificado para que el frontend lo persista.
    pub fn mark_profile_dirty(&mut self) {
        self.profile_dirty = true;
    }

    /// Borra el progreso local (la pantalla lo confirma antes con un prompt).
    pub fn reset_profile(&mut self) {
        self.profile = LocalProfile::new();
        self.profile_dirty = true;
    }

    /// Registra un partido del equipo propio (el local del amistoso).
    pub fn record_friendly_result(&mut self, goals_for: u8, goals_against: u8) {
        self.profile.record_match(goals_for, goals_against);
        self.profile_dirty = true;
    }

    /// Registra un intento de entrenamiento en el perfil.
    pub fn record_training_result(&mut self, drill: &str, points: u32, success: bool) {
        self.profile.record_training_result(drill, points, success);
        self.profile_dirty = true;
    }

    /// Registra una competición o escenario jugado.
    pub fn record_scenario_result(&mut self, scenario: &str, score: u32, completed: bool) {
        self.profile
            .record_scenario_result(scenario, score, completed);
        self.profile_dirty = true;
    }

    /// Registra una fecha de carrera en la escalera. `title` premia el título
    /// de liga (solo al cerrar la temporada en el primer puesto).
    pub fn record_ladder_result(
        &mut self,
        position: u32,
        goals_for: u8,
        goals_against: u8,
        title: bool,
    ) {
        self.profile.stats.record_match(goals_for, goals_against);
        self.profile
            .update_ladder(position, goals_for > goals_against, title);
        self.profile_dirty = true;
    }

    /// Registra el avance de la leyenda en su serie de temporadas.
    pub fn record_series_result(&mut self, season: u32, matches: u32, goals: u32, titles: u32) {
        self.profile.update_series(season, matches, goals, titles);
        self.profile_dirty = true;
    }

    // -- navegación --------------------------------------------------------

    pub fn navigate(&mut self, screen: Screen) {
        if self.screen == screen {
            return;
        }
        self.history.push(self.screen);
        self.screen = screen;
        self.cursor = 0;
        self.message = None;
        self.pending_prompt = None;
        if screen == Screen::SaveLoad {
            self.refresh_saves();
        }
        if screen == Screen::LegendSetup {
            self.refresh_legend_saves();
        }
        if screen == Screen::CareerSetup {
            self.refresh_career_saves();
        }
    }

    pub fn back(&mut self) {
        self.pending_prompt = None;
        // En el selector jerárquico «volver» sube un nivel antes de salir de la
        // pantalla: equipo -> división -> país -> salir.
        if self.screen == Screen::TeamPicker && self.picker_path.up() {
            self.cursor = 0;
            self.message = None;
            return;
        }
        match self.history.pop() {
            Some(previous) => {
                self.screen = previous;
                self.cursor = 0;
                self.message = None;
            }
            None => self.home(),
        }
    }

    pub fn home(&mut self) {
        self.history.clear();
        self.screen = Screen::MainMenu;
        self.cursor = 0;
        self.message = None;
        self.pending_prompt = None;
    }

    /// ¿El ítem en `index` es un encabezado de grupo (no activable)?
    fn is_heading(items: &[MenuItem], index: usize) -> bool {
        matches!(
            items.get(index).map(|item| &item.action),
            Some(Action::Heading)
        )
    }

    /// Mueve el cursor `dir` posiciones (con vuelta) salteando encabezados.
    fn step_cursor(&mut self, dir: isize) {
        let items = self.menu_items();
        let len = items.len();
        if len == 0 {
            self.cursor = 0;
            return;
        }
        let mut index = self.cursor.min(len - 1) as isize;
        for _ in 0..len {
            index = (index + dir).rem_euclid(len as isize);
            if !Self::is_heading(&items, index as usize) {
                self.cursor = index as usize;
                return;
            }
        }
    }

    pub fn cursor_up(&mut self) {
        self.step_cursor(-1);
    }

    pub fn cursor_down(&mut self) {
        self.step_cursor(1);
    }

    /// Coloca el cursor en `index`; si cae en un encabezado se mueve al ítem
    /// navegable más cercano (primero hacia abajo, después hacia arriba).
    pub fn set_cursor(&mut self, index: usize) {
        let items = self.menu_items();
        let len = items.len();
        if index >= len {
            return;
        }
        let mut target = index;
        while target < len && Self::is_heading(&items, target) {
            target += 1;
        }
        if target >= len {
            target = index;
            while Self::is_heading(&items, target) {
                if target == 0 {
                    return;
                }
                target -= 1;
            }
        }
        self.cursor = target;
    }

    fn next_seed(&mut self) -> u64 {
        self.seed = self
            .seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.seed
    }

    // -- menú de la pantalla actual ---------------------------------------

    pub fn menu_items(&self) -> Vec<MenuItem> {
        match self.screen {
            Screen::MainMenu => vec![
                item("Amistoso", Action::Navigate(Screen::FriendlySetup)),
                item("Competiciones", Action::Navigate(Screen::CompetitionMenu)),
                item("Draft", Action::Navigate(Screen::DraftSetup)),
                item("Escalera", Action::Navigate(Screen::LadderHub)),
                item("Torneo local", Action::Navigate(Screen::LocalSetup)),
                item("Escenarios", Action::Navigate(Screen::ScenarioCatalog)),
                item("Carrera offline", Action::Navigate(Screen::CareerSetup)),
                item("Ser leyenda", Action::Navigate(Screen::LegendSetup)),
                item("Entrenamiento", Action::Navigate(Screen::TrainingMenu)),
                item("Academia", Action::Navigate(Screen::AcademySetup)),
                item("Progreso", Action::Navigate(Screen::Profile)),
                item("Editor", Action::Navigate(Screen::EditorMenu)),
                item("Ajustes", Action::Navigate(Screen::Settings)),
                item("Guardar / Cargar", Action::Navigate(Screen::SaveLoad)),
                item("Salir", Action::Quit),
            ],
            Screen::Profile => vec![
                item(
                    "Borrar progreso local...",
                    Action::Prompt(PromptTarget::ProfileReset),
                ),
                item("Volver", Action::Back),
            ],
            Screen::FriendlySetup => {
                let home = self.friendly_home.map(|t| text_name(&self.world, t));
                let away = self.friendly_away.map(|t| text_name(&self.world, t));
                let mut items = vec![
                    item(
                        format!("Local: {}", home.unwrap_or_else(|| "elegir".into())),
                        Action::Pick(PickTarget::FriendlyHome),
                    ),
                    item(
                        format!("Visitante: {}", away.unwrap_or_else(|| "elegir".into())),
                        Action::Pick(PickTarget::FriendlyAway),
                    ),
                    item(
                        format!("Modo de partido: {}", self.multiplayer.mode().label()),
                        Action::Run(Command::CycleMatchMode),
                    ),
                    item(
                        format!("Formato: {}", self.friendly_format.label()),
                        Action::Run(Command::CycleFriendlyFormat),
                    ),
                    item(
                        format!("Controles: {}", self.multiplayer.summary()),
                        Action::Navigate(Screen::ControlsSetup),
                    ),
                    item(
                        format!("Serie: {}", self.party.rules.series_label()),
                        Action::Run(Command::CyclePartyRule(PartyRule::Series)),
                    ),
                    item(
                        format!(
                            "Reglas de casa: {}",
                            self.party.rules.house_summary()
                        ),
                        Action::Navigate(Screen::PartyRules),
                    ),
                    item(
                        format!(
                            "Equipos al azar: {}",
                            if self.party.rules.random_teams {
                                "Sí"
                            } else {
                                "No"
                            }
                        ),
                        Action::Run(Command::CyclePartyRule(PartyRule::RandomTeams)),
                    ),
                    item("Sortear equipos", Action::Run(Command::RandomizeFriendlyTeams)),
                ];
                // Un solo editor del once inicial por equipo: formación (tres
                // contextos), alineación, banco y capitán en la misma pantalla.
                for (label, team) in [
                    ("Once inicial local", self.friendly_home),
                    ("Once inicial visitante", self.friendly_away),
                ] {
                    if let Some(team) = team {
                        let formation = self
                            .world
                            .team(team)
                            .map(|t| t.tactics.formation.name.clone())
                            .unwrap_or_else(|| "-".into());
                        let lineup = self.lineups.get_or_auto(&self.world, team);
                        items.push(item(
                            format!(
                                "{label}: {formation} · {}",
                                lineup.summary(&self.world)
                            ),
                            Action::Prompt(PromptTarget::Lineup(team)),
                        ));
                    }
                }
                items.push(item("Jugar amistoso", Action::Run(Command::PlayFriendly)));
                if let Some(series) = &self.party.series {
                    if !series.is_finished() {
                        items.push(item(
                            format!(
                                "Reiniciar serie ({}-{})",
                                series.wins_home, series.wins_away
                            ),
                            Action::Run(Command::ResetPartySeries),
                        ));
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::PartyRules => {
                let mut items: Vec<MenuItem> = PartyRule::ALL
                    .iter()
                    .map(|rule| {
                        item(
                            format!(
                                "{}: {}",
                                rule.label(),
                                self.party.rules.value(*rule)
                            ),
                            Action::Run(Command::CyclePartyRule(*rule)),
                        )
                    })
                    .collect();
                if self.party.series.is_some() {
                    items.push(item(
                        "Reiniciar serie",
                        Action::Run(Command::ResetPartySeries),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::ControlsSetup => {
                let mut items: Vec<MenuItem> = vec![item(
                    format!("Modo de partido: {}", self.multiplayer.mode().label()),
                    Action::Run(Command::CycleMatchMode),
                )];
                for (seat, device) in self.multiplayer.active_slots() {
                    items.push(item(
                        format!(
                            "P{} · {} · {} {}",
                            seat.slot + 1,
                            seat.team_label(),
                            device.label(),
                            device.indicator()
                        ),
                        Action::Run(Command::CycleSlotDevice(seat.slot)),
                    ));
                }
                items.push(item(
                    "Botones del joystick",
                    Action::Run(Command::OpenPadMapping),
                ));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::MatchResult => vec![
                item(
                    "Jugar otro amistoso",
                    Action::Navigate(Screen::FriendlySetup),
                ),
                item("Menú principal", Action::Home),
            ],
            Screen::CompetitionMenu => {
                let mut items: Vec<MenuItem> = self
                    .world
                    .competitions
                    .values()
                    .map(|c| {
                        item(
                            format!(
                                "{} · {} · {} equipos",
                                c.name,
                                c.kind.label(),
                                c.teams.len()
                            ),
                            Action::OpenCompetition(c.id),
                        )
                    })
                    .collect();
                items.push(item(
                    "Nueva competición personalizada",
                    Action::Run(Command::NewCustomCompetition),
                ));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CompetitionDetail => {
                let Some(competition) = self.selected_competition else {
                    return vec![item("Volver", Action::Back)];
                };
                let matches = self
                    .world
                    .competition(competition)
                    .map(|c| c.teams.len())
                    .unwrap_or(0);
                vec![
                    item(
                        format!("Equipos ({matches})"),
                        Action::Navigate(Screen::CompetitionTeams),
                    ),
                    item(
                        "Reglas y formato",
                        Action::Navigate(Screen::CompetitionRules),
                    ),
                    item(
                        "Jugar competición (simular)",
                        Action::Run(Command::PlayCompetition(competition)),
                    ),
                    item(
                        "Eliminar competición",
                        Action::Run(Command::DeleteCompetition(competition)),
                    ),
                    item("Volver", Action::Back),
                ]
            }
            Screen::CompetitionTeams => {
                let Some(competition) = self.selected_competition else {
                    return vec![item("Volver", Action::Back)];
                };
                let mut items = vec![
                    item(
                        "Agregar equipo...",
                        Action::Pick(PickTarget::CompetitionTeam(competition)),
                    ),
                    item(
                        "Agregar todos los equipos",
                        Action::Run(Command::AddAllTeamsToCompetition(competition)),
                    ),
                ];
                for team in self.world.teams_of(competition) {
                    items.push(item(
                        format!("Quitar {}", team.name),
                        Action::Run(Command::RemoveTeamFromCompetition(competition, team.id)),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CompetitionRules => {
                let Some(competition) = self.selected_competition else {
                    return vec![item("Volver", Action::Back)];
                };
                let mut items = Vec::new();
                for field in COMPETITION_FIELDS {
                    items.push(item(
                        format!(
                            "{}: {}",
                            field.label(),
                            field.current(&self.world, competition)
                        ),
                        Action::Prompt(PromptTarget::Competition(competition, field)),
                    ));
                }
                for field in COMPETITION_RULE_FIELDS {
                    items.push(item(
                        format!(
                            "{}: {}",
                            field.label(),
                            field.current(&self.world, competition)
                        ),
                        Action::Prompt(PromptTarget::CompetitionRule(competition, field)),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CompetitionResult => vec![
                item(
                    "Volver a la competición",
                    Action::Navigate(Screen::CompetitionDetail),
                ),
                item("Menú principal", Action::Home),
            ],
            Screen::CustomCompetitionEditor => {
                let mut items: Vec<MenuItem> = CUSTOM_FIELDS
                    .iter()
                    .map(|field| {
                        item(
                            format!("{}: {}", field.label(), self.custom.current(*field)),
                            Action::Prompt(PromptTarget::Custom(*field)),
                        )
                    })
                    .collect();
                items.push(item(
                    format!("Equipos elegidos: {}", self.custom.spec.teams.len()),
                    Action::Pick(PickTarget::CustomTeam),
                ));
                items.push(item(
                    "Agregar todos los equipos",
                    Action::Run(Command::AddAllTeamsToCustom),
                ));
                items.push(item(
                    "Limpiar equipos",
                    Action::Run(Command::ClearCustomTeams),
                ));
                items.push(item(
                    "Crear competición",
                    Action::Run(Command::CommitCustomCompetition),
                ));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CareerSetup => {
                let team = self
                    .career_team
                    .map(|t| text_name(&self.world, t))
                    .unwrap_or_else(|| "elegir".into());
                let mut items = vec![
                    item(
                        format!("Equipo: {team}"),
                        Action::Pick(PickTarget::CareerTeam),
                    ),
                    item("Iniciar carrera", Action::Run(Command::StartCareer)),
                ];
                for slot in &self.career_saves {
                    items.push(item(
                        format!("Cargar carrera {}", slot.name),
                        Action::Run(Command::LoadCareer(slot.name.clone())),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CareerHub => {
                let mut items = Vec::new();
                if let Some(career) = &self.career {
                    if career.finished {
                        items.push(item(
                            "Nueva temporada",
                            Action::Run(Command::NewCareerSeason),
                        ));
                    } else {
                        items.push(item(
                            "Jugar siguiente jornada",
                            Action::Run(Command::AdvanceCareerRound),
                        ));
                    }
                    if !career.finished {
                        items.push(item(
                            "Simular resto de la temporada",
                            Action::Run(Command::SimulateCareerSeason),
                        ));
                    }
                }
                items.push(item("Ver tabla", Action::Navigate(Screen::CareerTable)));
                items.push(item(
                    "Mercado de fichajes",
                    Action::Navigate(Screen::CareerMarket),
                ));
                items.push(item("Ver plantel", Action::Navigate(Screen::CareerSquad)));
                if let Some(career) = &self.career {
                    items.push(item(
                        format!("Contratos y salarios ({})", career.contracts.len()),
                        Action::Navigate(Screen::CareerContracts),
                    ));
                    items.push(item(
                        "Historial y palmarés",
                        Action::Navigate(Screen::CareerHistory),
                    ));
                    items.push(item(
                        "Cantera y desarrollo",
                        Action::Navigate(Screen::CareerAcademy),
                    ));
                    items.push(item(
                        "Semana de trabajo",
                        Action::Navigate(Screen::CareerWeek),
                    ));
                    if let Some(national) = career.national_team {
                        items.push(item(
                            format!("Selección: {}", text_name(&self.world, national)),
                            Action::Navigate(Screen::CareerNational),
                        ));
                    }
                    if !career.job_offers.is_empty() {
                        items.push(item(
                            format!("Ofertas de trabajo ({})", career.job_offers.len()),
                            Action::Navigate(Screen::CareerJobs),
                        ));
                    }
                }
                items.push(item(
                    "Guardar carrera...",
                    Action::Prompt(PromptTarget::CareerSave),
                ));
                items.push(item("Guardar / Cargar", Action::Navigate(Screen::SaveLoad)));
                items.push(item("Terminar carrera", Action::Run(Command::EndCareer)));
                items.push(item("Menú principal", Action::Home));
                items
            }
            Screen::CareerTable => vec![item("Volver", Action::Back)],
            Screen::CareerAcademy => vec![item("Volver", Action::Back)],
            Screen::CareerWeek => {
                let mut items = Vec::new();
                if let Some(career) = &self.career {
                    let focus = career
                        .training_focus
                        .map(|focus| focus.label().to_string())
                        .unwrap_or_else(|| "sin plan".into());
                    items.push(item(
                        format!("Enfoque semanal: {focus} (cambiar)"),
                        Action::Run(Command::CycleCareerTraining),
                    ));
                    items.push(item(
                        format!(
                            "Entrenamiento individual ({}/{} cupos)",
                            career.individual_training.active_count(),
                            INDIVIDUAL_TRAINING_SLOTS
                        ),
                        Action::Navigate(Screen::CareerTraining),
                    ));
                    items.push(item("Charla de equipo", Action::Heading));
                    for tone in TEAM_TALK_TONES {
                        items.push(item(
                            format!("Vestuario · {}", tone.label()),
                            Action::Run(Command::CareerTalk(tone, TalkVenue::LockerRoom)),
                        ));
                    }
                    items.push(item("Conferencia de prensa", Action::Heading));
                    for tone in TEAM_TALK_TONES {
                        items.push(item(
                            format!("Prensa · {}", tone.label()),
                            Action::Run(Command::CareerTalk(tone, TalkVenue::PressRoom)),
                        ));
                    }
                    if !career.national_offers.is_empty() {
                        items.push(item("Ofertas de selecciones", Action::Heading));
                        for (index, offer) in career.national_offers.iter().enumerate() {
                            items.push(item(
                                format!("Aceptar {}", offer.label()),
                                Action::Run(Command::AcceptNationalOffer(index)),
                            ));
                        }
                        items.push(item(
                            "Rechazar ofertas de selección",
                            Action::Run(Command::DeclineNationalOffers),
                        ));
                    }
                    if let Some(national) = career.national_team {
                        items.push(item("Selección nacional", Action::Heading));
                        items.push(item(
                            format!(
                                "Convocatoria de {}",
                                text_name(&self.world, national)
                            ),
                            Action::Navigate(Screen::CareerNational),
                        ));
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CareerTraining => {
                let mut items = Vec::new();
                if let Some(career) = &self.career {
                    items.push(item(
                        format!(
                            "Asignar plan a jugador... ({}/{} cupos)",
                            career.individual_training.active_count(),
                            INDIVIDUAL_TRAINING_SLOTS
                        ),
                        Action::Pick(PickTarget::CareerTrainingPlayer),
                    ));
                    if career.individual_training.is_empty() {
                        items.push(item(
                            "Sin planes individuales: el plantel sigue el enfoque de equipo",
                            Action::Heading,
                        ));
                    }
                    for plan in career.individual_training.plans() {
                        let name = self
                            .world
                            .player(plan.player)
                            .map(|footballer| footballer.name.clone())
                            .unwrap_or_else(|| format!("#{}", plan.player.0));
                        items.push(item(
                            format!("{name} · {} · foco {} (cambiar)", plan.status_label(), plan.focus.label()),
                            Action::Run(Command::CycleIndividualFocus(plan.player)),
                        ));
                        items.push(item(
                            format!("   habilidad objetivo: {} (cambiar)", plan.ability.label()),
                            Action::Run(Command::CycleIndividualAbility(plan.player)),
                        ));
                        items.push(item(
                            format!("   intensidad: {} (cambiar)", plan.intensity.label()),
                            Action::Run(Command::CycleIndividualIntensity(plan.player)),
                        ));
                        items.push(item(
                            "   cancelar plan",
                            Action::Run(Command::CancelIndividualTraining(plan.player)),
                        ));
                    }
                    if career.individual_training.plans().any(|plan| plan.is_complete()) {
                        items.push(item(
                            "Quitar planes completados",
                            Action::Run(Command::ClearCompletedIndividualTraining),
                        ));
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CareerNational => {
                let mut items = Vec::new();
                if let Some(career) = &self.career {
                    if let Some(national) = career.national_team {
                        items.push(item(
                            "Convocar jugador...",
                            Action::Pick(PickTarget::CallUpNational(national)),
                        ));
                        items.push(item(
                            "Auto-convocar",
                            Action::Run(Command::AutoCallUp(national)),
                        ));
                        items.push(item(
                            "Alinear XI",
                            Action::Prompt(PromptTarget::Lineup(national)),
                        ));
                        items.push(item(
                            "Confirmar convocatoria",
                            Action::Run(Command::ConfirmNationalSquad(national)),
                        ));
                        if let Some(squad) = self.world.national_squad(national) {
                            items.push(item("Quitar de la convocatoria", Action::Heading));
                            for player in squad.players.clone() {
                                let name = self
                                    .world
                                    .player(player)
                                    .map(|footballer| footballer.name.clone())
                                    .unwrap_or_else(|| format!("#{}", player.0));
                                items.push(item(
                                    format!("Quitar {name}"),
                                    Action::Run(Command::RemoveCallUp(national, player)),
                                ));
                            }
                        }
                    } else {
                        items.push(item(
                            "Todavía no dirigís ninguna selección",
                            Action::Heading,
                        ));
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CareerSquad => {
                let mut items = Vec::new();
                if let Some(career) = &self.career {
                    items.push(item(
                        format!(
                            "Entrenamiento individual ({}/{} cupos)",
                            career.individual_training.active_count(),
                            INDIVIDUAL_TRAINING_SLOTS
                        ),
                        Action::Navigate(Screen::CareerTraining),
                    ));
                    let mut squad = career.squad_players(&self.world);
                    squad.sort_by_key(|id| {
                        std::cmp::Reverse(self.world.player(*id).map(|p| p.overall()).unwrap_or(0))
                    });
                    for player in squad {
                        if let Some(p) = self.world.player(player) {
                            items.push(item(
                                format!(
                                    "Vender {} · {} ({}) · valor {}",
                                    p.name,
                                    p.position.short(),
                                    p.overall(),
                                    crate::career::player_value(p)
                                ),
                                Action::Run(Command::SellCareerPlayer(player)),
                            ));
                        }
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CareerMarket => {
                let mut items = Vec::new();
                if let Some(career) = &self.career {
                    let offers = career.market.pending_offers();
                    if !offers.is_empty() {
                        items.push(item("Ofertas por tus jugadores", Action::Heading));
                        for (index, offer) in offers.iter().take(5) {
                            let player = self
                                .world
                                .player(offer.player)
                                .map(|footballer| footballer.name.clone())
                                .unwrap_or_else(|| format!("#{}", offer.player.0));
                            let club = self
                                .world
                                .team(offer.club)
                                .map(|team| team.short_name.clone())
                                .unwrap_or_else(|| format!("EQ{}", offer.club.0));
                            // El encabezado lleva club, jugador y monto: se
                            // dibuja más chico y entra completo, mientras las
                            // acciones quedan cortas y legibles.
                            items.push(item(
                                format!("{club} ofrece {} por {player}", offer.fee),
                                Action::Heading,
                            ));
                            items.push(item(
                                "Aceptar oferta",
                                Action::Run(Command::AcceptCareerOffer(*index)),
                            ));
                            items.push(item(
                                "Contraofertar",
                                Action::Run(Command::CounterCareerOffer(*index)),
                            ));
                            items.push(item(
                                "Rechazar oferta",
                                Action::Run(Command::RejectCareerOffer(*index)),
                            ));
                        }
                    }
                    if !career.market.pending_transfers.is_empty() {
                        items.push(item("Contraofertas de compra", Action::Heading));
                        for pending in &career.market.pending_transfers {
                            let name = self
                                .world
                                .player(pending.player)
                                .map(|footballer| footballer.name.clone())
                                .unwrap_or_else(|| format!("#{}", pending.player.0));
                            items.push(item(
                                format!("{name} · te piden {}", pending.counter),
                                Action::Heading,
                            ));
                            items.push(item(
                                "Aceptar contraoferta",
                                Action::Run(Command::AcceptCareerTransferCounter(pending.player)),
                            ));
                        }
                    }
                    if !career.market.loans.is_empty() {
                        items.push(item("Cesiones activas", Action::Heading));
                        for loan in &career.market.loans {
                            items.push(item(loan.label(&self.world), Action::Heading));
                        }
                    }
                    items.push(item("Jugadores en el mercado", Action::Heading));
                    for (position, player) in
                        career.market_candidates(&self.world).into_iter().enumerate()
                    {
                        if let Some(p) = self.world.player(player) {
                            items.push(MenuItem::with_hint(
                                format!("Fichar: {}", p.name),
                                format!(
                                    "{} {} · {} · valor {}",
                                    p.position.short(),
                                    p.overall(),
                                    p.team
                                        .and_then(|team| self.world.team(team))
                                        .map(|team| team.short_name.clone())
                                        .unwrap_or_else(|| "libre".into()),
                                    crate::career::player_value(p)
                                ),
                                Action::Run(Command::SignCareerTarget(player)),
                            ));
                            if position < 6 {
                                items.push(item(
                                    format!("Negociar por {}", p.name),
                                    Action::Run(Command::NegotiateCareerTransfer(player)),
                                ));
                            }
                            if position < 3 {
                                items.push(item(
                                    format!("Pedir cesión de {}", p.name),
                                    Action::Run(Command::RequestCareerLoan(player)),
                                ));
                            }
                        }
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CareerContracts => {
                let mut items = Vec::new();
                if let Some(career) = &self.career {
                    let mut squad = career.squad_players(&self.world);
                    squad.sort_by_key(|id| {
                        (
                            career
                                .contract_of(*id)
                                .map(|contract| contract.years)
                                .unwrap_or(0),
                            std::cmp::Reverse(
                                self.world.player(*id).map(|p| p.overall()).unwrap_or(0),
                            ),
                        )
                    });
                    for player in squad {
                        if let Some(footballer) = self.world.player(player) {
                            let contract = career.contract_of(player);
                            // Encabezado por jugador con lo que hay que saber de un
                            // vistazo: quién es y cuántos años le quedan. El detalle
                            // completo (sueldo, cláusula, primas) va en la pista de
                            // "Renovar contrato", que tiene más ancho que el título.
                            let (heading, detail) = match contract {
                                Some(contract) => (
                                    format!(
                                        "{} · {} año{} restante{} · sueldo {}",
                                        footballer.name,
                                        contract.years,
                                        if contract.years == 1 { "" } else { "s" },
                                        if contract.years == 1 { "" } else { "s" },
                                        contract.wage
                                    ),
                                    contract.label(),
                                ),
                                None => (
                                    format!("{} · sin contrato", footballer.name),
                                    "sin contrato".to_string(),
                                ),
                            };
                            items.push(item(heading, Action::Heading));
                            items.push(MenuItem::with_hint(
                                "Renovar contrato",
                                detail,
                                Action::Run(Command::RenewCareerContract(player)),
                            ));
                            match career.market.pending_renewal(player) {
                                Some(pending) => items.push(MenuItem::with_hint(
                                    "Aceptar pedido",
                                    pending.demand.label(),
                                    Action::Run(Command::AcceptCareerRenewal(player)),
                                )),
                                None => items.push(item(
                                    "Negociar renovación",
                                    Action::Run(Command::NegotiateCareerRenewal(player)),
                                )),
                            }
                        }
                    }
                    if career.manager_years <= 1 {
                        items.push(MenuItem::with_hint(
                            "Renovar contrato del técnico",
                            format!(
                                "{} año{} restante{}",
                                career.manager_years,
                                if career.manager_years == 1 { "" } else { "s" },
                                if career.manager_years == 1 { "" } else { "s" }
                            ),
                            Action::Run(Command::RenewManagerContract),
                        ));
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CareerHistory => vec![item("Volver", Action::Back)],
            Screen::CareerJobs => {
                let mut items = Vec::new();
                if let Some(career) = &self.career {
                    for (index, offer) in career.job_offers.iter().enumerate() {
                        items.push(item(
                            format!("Aceptar {}", offer.label(&self.world)),
                            Action::Run(Command::AcceptCareerJob(index)),
                        ));
                    }
                    if !career.job_offers.is_empty() {
                        items.push(item(
                            "Seguir en el club",
                            Action::Run(Command::DeclineCareerJobs),
                        ));
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::LegendSetup => {
                let mut items: Vec<MenuItem> = LEGEND_FIELDS
                    .iter()
                    .map(|field| {
                        item(
                            format!("{}: {}", field.label(), field.current(&self.legend_setup)),
                            Action::Prompt(PromptTarget::Legend(*field)),
                        )
                    })
                    .collect();
                let club = self
                    .legend_setup
                    .club
                    .map(|team| text_name(&self.world, team))
                    .unwrap_or_else(|| "elegir".into());
                items.push(item(
                    format!("Club: {club}"),
                    Action::Pick(PickTarget::LegendClub),
                ));
                items.push(item("Iniciar leyenda", Action::Run(Command::StartLegend)));
                for slot in &self.legend_saves {
                    items.push(item(
                        format!("Cargar leyenda {}", slot.name),
                        Action::Run(Command::LoadLegend(slot.name.clone())),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::LegendHub => {
                let mut items = Vec::new();
                match &self.legend {
                    Some(legend) if legend.retired => {
                        items.push(item("Ver resumen", Action::Navigate(Screen::LegendStats)));
                        items.push(item("Nueva leyenda", Action::Run(Command::ResetLegend)));
                    }
                    Some(legend) => {
                        if legend.season_finished {
                            items.push(item(
                                "Nueva temporada",
                                Action::Run(Command::NewLegendSeason),
                            ));
                            items.push(item(
                                format!("Mercado de pases ({})", legend.offers.len()),
                                Action::Navigate(Screen::LegendMarket),
                            ));
                        } else {
                            items.push(item(
                                "Jugar siguiente jornada",
                                Action::Run(Command::AdvanceLegendRound),
                            ));
                            items.push(item(
                                "Simular resto de la temporada",
                                Action::Run(Command::SimulateLegendSeason),
                            ));
                        }
                        if legend.can_retire() {
                            items.push(item("Retirarse", Action::Run(Command::RetireLegend)));
                        }
                        items.push(item("Estadísticas", Action::Navigate(Screen::LegendStats)));
                        if legend.contract_years <= 1 {
                            items.push(item(
                                format!(
                                    "Renovar contrato ({} año restante)",
                                    legend.contract_years
                                ),
                                Action::Run(Command::RenewLegendContract),
                            ));
                        }
                        items.push(item(
                            "Guardar leyenda...",
                            Action::Prompt(PromptTarget::LegendSave),
                        ));
                    }
                    None => {}
                }
                items.push(item("Menú principal", Action::Home));
                items
            }
            Screen::LegendStats => vec![item("Volver", Action::Back)],
            Screen::LegendMarket => {
                let mut items = Vec::new();
                if let Some(legend) = &self.legend {
                    if legend.season_finished && !legend.retired {
                        for (index, offer) in legend.offers.iter().enumerate() {
                            items.push(item(
                                format!(
                                    "Aceptar oferta de {} · sueldo {}",
                                    text_name(&self.world, offer.club),
                                    offer.wage
                                ),
                                Action::Run(Command::AcceptLegendOffer(index)),
                            ));
                        }
                        items.push(item(
                            format!("Quedarse en {}", text_name(&self.world, legend.club)),
                            Action::Run(Command::StayLegendClub),
                        ));
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::TrainingMenu => {
                let player = self
                    .training
                    .player
                    .and_then(|id| self.world.player(id))
                    .map(|p| format!("{} ({}, {})", p.name, p.position.short(), p.overall()))
                    .unwrap_or_else(|| "elegir".into());
                let mut items = vec![item(
                    format!("Jugador: {player}"),
                    Action::Pick(PickTarget::TrainingPlayer),
                )];
                items.push(item(
                    "Academia de entrenamiento",
                    Action::Navigate(Screen::AcademySetup),
                ));
                for drill in TRAINING_DRILLS {
                    items.push(item(
                        drill.label(),
                        Action::Run(Command::RunTraining(drill)),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::TrainingSession => vec![
                item("Intentar", Action::Run(Command::TrainingAttempt)),
                item("Reiniciar sesión", Action::Run(Command::ResetTraining)),
                item("Cambiar ejercicio", Action::Back),
                item("Menú principal", Action::Home),
            ],
            Screen::AcademySetup => {
                let mut items: Vec<MenuItem> = AcademyField::ALL
                    .iter()
                    .map(|field| {
                        item(
                            format!("{}: {}", field.label(), self.academy.value(*field)),
                            Action::Run(Command::CycleAcademy(*field, 1)),
                        )
                    })
                    .collect();
                items.push(item("Empezar sesión", Action::Run(Command::StartAcademy)));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::AcademySession => vec![
                item("Terminar sesión", Action::Run(Command::FinishAcademy)),
                item("Reiniciar sesión", Action::Run(Command::RestartAcademy)),
                item("Cambiar ejercicio", Action::Back),
                item("Menú principal", Action::Home),
            ],
            Screen::AcademyResult => vec![
                item("Repetir ejercicio", Action::Run(Command::StartAcademy)),
                item(
                    "Cambiar configuración",
                    Action::Navigate(Screen::AcademySetup),
                ),
                item("Menú principal", Action::Home),
            ],
            Screen::ScenarioCatalog => {
                let mut items: Vec<MenuItem> = self
                    .scenarios
                    .cards()
                    .iter()
                    .enumerate()
                    .map(|(index, card)| {
                        let best = self
                            .profile
                            .scenario_record(&card.id)
                            .filter(|record| record.best_stars > 0)
                            .map(|record| format!(" · {}", "*".repeat(record.best_stars as usize)))
                            .unwrap_or_default();
                        item(
                            format!("{} · {}{best}", card.name, card.spec.objective.label()),
                            Action::Run(Command::OpenScenario(index)),
                        )
                    })
                    .collect();
                items.push(item(
                    "Aceptar código...",
                    Action::Prompt(PromptTarget::ScenarioCode),
                ));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::ScenarioDetail => vec![
                item("Jugar escenario", Action::Run(Command::PlayScenario)),
                item(
                    "Aceptar código...",
                    Action::Prompt(PromptTarget::ScenarioCode),
                ),
                item("Volver", Action::Back),
            ],
            Screen::ScenarioMatch => vec![
                item("Simular partido", Action::Run(Command::SimulateScenario)),
                item("Abandonar escenario", Action::Back),
                item("Menú principal", Action::Home),
            ],
            Screen::ScenarioResult => vec![
                item("Repetir escenario", Action::Run(Command::PlayScenario)),
                item(
                    "Volver al catálogo",
                    Action::Navigate(Screen::ScenarioCatalog),
                ),
                item("Menú principal", Action::Home),
            ],
            Screen::DraftSetup => {
                let spec = &self.draft.spec;
                let mut items = vec![
                    item(
                        format!(
                            "Liga de origen: {}",
                            self.draft.competition_label(&self.world)
                        ),
                        Action::Run(Command::DraftCycleCompetition(1)),
                    ),
                    item(
                        format!("Nivel mínimo: {}", spec.pool_filter.min_level),
                        Action::Run(Command::DraftCycleLevel(true, 1)),
                    ),
                    item(
                        format!("Nivel máximo: {}", spec.pool_filter.max_level),
                        Action::Run(Command::DraftCycleLevel(false, 1)),
                    ),
                    item(
                        format!(
                            "Presupuesto: {}",
                            if spec.pool_filter.budget == 0 {
                                "sin tope".to_string()
                            } else {
                                spec.pool_filter.budget.to_string()
                            }
                        ),
                        Action::Run(Command::DraftCycleBudget),
                    ),
                    item(
                        format!("Formación: {}", formation_label(spec.formation.line_counts())),
                        Action::Run(Command::DraftCycleFormation),
                    ),
                    item(
                        format!(
                            "Elige primero: {}",
                            if spec.human_first { "humano" } else { "IA" }
                        ),
                        Action::Run(Command::DraftToggleHumanFirst),
                    ),
                ];
                if self.draft.state.is_some() {
                    items.push(item(
                        "Ir al tablero",
                        Action::Navigate(Screen::DraftBoard),
                    ));
                }
                if crate::modes::DraftMode::has_save(&self.save_dir) {
                    items.push(item("Reanudar draft guardado", Action::Run(Command::DraftLoad)));
                }
                items.push(item("Empezar draft", Action::Run(Command::DraftStart)));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::DraftBoard => {
                let mut items = vec![item(
                    format!("Puesto: {}", self.draft.position_filter_label()),
                    Action::Run(Command::DraftCyclePositionFilter),
                )];
                if !self.draft.is_finished() {
                    items.push(item(
                        "Elegir el mejor disponible",
                        Action::Run(Command::DraftBestPick),
                    ));
                    let shortlist = self.draft.shortlist.clone();
                    if let Some(state) = &self.draft.state {
                        for id in shortlist {
                            if let Some(player) = state.player(id) {
                                items.push(item(
                                    format!(
                                        "Elegir: {} · {} · media {}",
                                        player.name,
                                        player.primary.short(),
                                        player.overall
                                    ),
                                    Action::Run(Command::DraftPick(id)),
                                ));
                            }
                        }
                    }
                } else {
                    items.push(item(
                        "Jugar final única",
                        Action::Run(Command::DraftBuildTournament(2)),
                    ));
                    items.push(item(
                        "Mini torneo de 4 equipos",
                        Action::Run(Command::DraftBuildTournament(4)),
                    ));
                    items.push(item(
                        "Mini torneo de 8 equipos",
                        Action::Run(Command::DraftBuildTournament(8)),
                    ));
                }
                items.push(item("Guardar draft", Action::Run(Command::DraftSave)));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::DraftTournament => {
                let complete = self
                    .draft
                    .tournament
                    .as_ref()
                    .map(|tournament| tournament.bracket.is_complete())
                    .unwrap_or(true);
                let mut items = Vec::new();
                if !complete {
                    items.push(item(
                        "Jugar la ronda actual",
                        Action::Run(Command::DraftPlayTournament),
                    ));
                    items.push(item(
                        "Simular el torneo",
                        Action::Run(Command::DraftSimulateTournament),
                    ));
                }
                items.push(item(
                    "Volver al tablero",
                    Action::Navigate(Screen::DraftBoard),
                ));
                items
            }
            Screen::LadderHub => {
                let mut items = Vec::new();
                match &self.ladder.state {
                    Some(state) if state.is_season_complete() => items.push(item(
                        "Cerrar temporada (ascenso/descenso)",
                        Action::Run(Command::LadderCloseSeason),
                    )),
                    Some(_) => items.push(item(
                        "Jugar el próximo partido",
                        Action::Run(Command::LadderPlayNext),
                    )),
                    None => {}
                }
                if self.ladder.state.is_some() {
                    items.push(item("Guardar escalera", Action::Run(Command::LadderSave)));
                }
                if crate::modes::LadderMode::has_save(&self.save_dir) {
                    items.push(item("Cargar escalera guardada", Action::Run(Command::LadderLoad)));
                }
                items.push(item("Nueva escalera", Action::Run(Command::LadderStart)));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::LocalSetup => {
                let spec = &self.local.spec;
                let mut items = vec![
                    item(
                        format!("Formato: {}", spec.format.label()),
                        Action::Run(Command::LocalCycleFormat),
                    ),
                    item(
                        format!("Humanos: {}", spec.human_count()),
                        Action::Run(Command::LocalCycleHumans(1)),
                    ),
                ];
                for (index, player) in spec.players.iter().enumerate() {
                    items.push(item(
                        format!(
                            "H{} · {}: {}",
                            index + 1,
                            player.name,
                            text_name(&self.world, player.team)
                        ),
                        Action::Pick(PickTarget::LocalTeam(index)),
                    ));
                }
                items.push(item(
                    format!(
                        "Completar con IA: {}",
                        if spec.ai_fill { "sí" } else { "no" }
                    ),
                    Action::Run(Command::LocalCycleAiFill),
                ));
                items.push(item(
                    format!("Partidos por cruce: {}", spec.legs),
                    Action::Run(Command::LocalCycleLegs),
                ));
                if self.local.state.is_some() {
                    items.push(item("Ir a la tabla", Action::Navigate(Screen::LocalTable)));
                }
                if crate::modes::LocalMode::has_save(&self.save_dir) {
                    items.push(item("Continuar torneo guardado", Action::Run(Command::LocalLoad)));
                }
                items.push(item("Empezar torneo", Action::Run(Command::LocalStart)));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::LocalTable => {
                let mut items = Vec::new();
                if !self.local.finished() {
                    items.push(item(
                        "Jugar el próximo partido",
                        Action::Run(Command::LocalPlayNext),
                    ));
                    items.push(item(
                        "Jugar la fecha completa",
                        Action::Run(Command::LocalPlayRound),
                    ));
                }
                items.push(item("Guardar torneo", Action::Run(Command::LocalSave)));
                items.push(item(
                    "Volver a la configuración",
                    Action::Navigate(Screen::LocalSetup),
                ));
                items
            }
            Screen::EditorMenu => vec![
                item("Equipos", Action::Navigate(Screen::TeamList)),
                item("Jugadores", Action::Navigate(Screen::PlayerList)),
                item(
                    "Competiciones y reglas",
                    Action::Navigate(Screen::CompetitionEditor),
                ),
                item(
                    "Crear competición personalizada",
                    Action::Run(Command::NewCustomCompetition),
                ),
                item("Validar mundo", Action::Run(Command::ValidateWorld)),
                item("Volver", Action::Back),
            ],
            Screen::TeamList => {
                let mut items = vec![item("Crear equipo", Action::Prompt(PromptTarget::NewTeam))];
                for team in self.world.teams.values() {
                    items.push(item(
                        format!("{} ({} jugadores)", team.name, team.squad.len()),
                        Action::OpenTeam(team.id),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::TeamEditor => {
                let Some(team) = self.selected_team else {
                    return vec![item("Volver", Action::Back)];
                };
                let mut items: Vec<MenuItem> = TEAM_FIELDS
                    .iter()
                    .map(|field| {
                        item(
                            format!("{}: {}", field.label(), field.current(&self.world, team)),
                            Action::Prompt(PromptTarget::Team(team, *field)),
                        )
                    })
                    .collect();
                let squad = self.world.team(team).map(|t| t.squad.len()).unwrap_or(0);
                items.push(item(
                    format!("Plantilla ({squad} jugadores)"),
                    Action::Navigate(Screen::TeamSquad),
                ));
                let lineup = self.lineups.get_or_auto(&self.world, team);
                items.push(item(
                    format!("Alineación: XI {}", lineup.overall(&self.world)),
                    Action::Prompt(PromptTarget::Lineup(team)),
                ));
                items.push(item(
                    "Eliminar equipo",
                    Action::Run(Command::DeleteTeam(team)),
                ));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::TeamSquad => {
                let Some(team) = self.selected_team else {
                    return vec![item("Volver", Action::Back)];
                };
                // Una selección no tiene acciones de club: sólo convocatoria.
                if rb_data::international::is_national_team(&self.world, team) {
                    let mut items = vec![
                        item(
                            "Convocar jugador...",
                            Action::Pick(PickTarget::CallUpNational(team)),
                        ),
                        item("Auto-convocar", Action::Run(Command::AutoCallUp(team))),
                        item(
                            "Alinear XI",
                            Action::Prompt(PromptTarget::Lineup(team)),
                        ),
                        item(
                            "Confirmar convocatoria",
                            Action::Run(Command::ConfirmNationalSquad(team)),
                        ),
                    ];
                    if let Some(squad) = self.world.national_squad(team) {
                        for player in squad.players.clone() {
                            let name = self
                                .world
                                .player(player)
                                .map(|footballer| footballer.name.clone())
                                .unwrap_or_else(|| format!("#{}", player.0));
                            items.push(item(
                                format!("Quitar {name}"),
                                Action::Run(Command::RemoveCallUp(team, player)),
                            ));
                        }
                    }
                    items.push(item("Volver", Action::Back));
                    return items;
                }
                let mut items = vec![
                    item(
                        "Crear jugador",
                        Action::Prompt(PromptTarget::NewPlayer { team: Some(team) }),
                    ),
                    item(
                        "Fichar agente libre...",
                        Action::Pick(PickTarget::SignFreeAgentToTeam(team)),
                    ),
                ];
                for player in self.world.players_of(team) {
                    items.push(item(
                        format!(
                            "{} {} ({}, {})",
                            player.number,
                            player.name,
                            player.position.short(),
                            player.overall()
                        ),
                        Action::OpenPlayer(player.id),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::PlayerList => {
                let mut players: Vec<&rb_data::Player> = self.world.players.values().collect();
                players.sort_by(|a, b| b.overall().cmp(&a.overall()).then(a.id.cmp(&b.id)));
                let mut items = vec![item(
                    "Crear jugador",
                    Action::Prompt(PromptTarget::NewPlayer { team: None }),
                )];
                for player in players {
                    let team = player
                        .team
                        .map(|t| crate::text::team_short(&self.world, t))
                        .unwrap_or_else(|| "LIB".into());
                    items.push(item(
                        format!(
                            "{} · {} ({}, {})",
                            team,
                            player.name,
                            player.position.short(),
                            player.overall()
                        ),
                        Action::OpenPlayer(player.id),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::PlayerEditor => {
                let Some(player) = self.selected_player else {
                    return vec![item("Volver", Action::Back)];
                };
                let mut items: Vec<MenuItem> = PLAYER_FIELDS
                    .iter()
                    .map(|field| {
                        item(
                            format!("{}: {}", field.label(), field.current(&self.world, player)),
                            Action::Prompt(PromptTarget::Player(player, *field)),
                        )
                    })
                    .collect();
                items.push(item(
                    "Atributos",
                    Action::Navigate(Screen::PlayerAttributes),
                ));
                items.push(item(
                    "Transferir a equipo...",
                    Action::Pick(PickTarget::PlayerTeam(player)),
                ));
                items.push(item(
                    "Dejar libre",
                    Action::Run(Command::ReleasePlayer(player)),
                ));
                items.push(item(
                    "Eliminar jugador",
                    Action::Run(Command::DeletePlayer(player)),
                ));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::PlayerAttributes => {
                let Some(player) = self.selected_player else {
                    return vec![item("Volver", Action::Back)];
                };
                let mut items: Vec<MenuItem> = ATTRIBUTES
                    .iter()
                    .map(|attribute| {
                        item(
                            format!(
                                "{}: {}",
                                attribute.label(),
                                attribute_current(&self.world, player, *attribute)
                            ),
                            Action::Prompt(PromptTarget::PlayerAttribute(player, *attribute)),
                        )
                    })
                    .collect();
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::CompetitionEditor => {
                let mut items = vec![
                    item("Crear liga", Action::Run(Command::NewLeague)),
                    item("Crear copa", Action::Run(Command::NewCup)),
                    item(
                        "Crear competición personalizada",
                        Action::Run(Command::NewCustomCompetition),
                    ),
                ];
                for competition in self.world.competitions.values() {
                    items.push(item(
                        format!(
                            "{} · {} · {} equipos",
                            competition.name,
                            competition.kind.label(),
                            competition.teams.len()
                        ),
                        Action::OpenCompetition(competition.id),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::Settings => {
                let mut items: Vec<MenuItem> = SETTINGS_FIELDS
                    .iter()
                    .map(|field| {
                        item(
                            format!("{}: {}", field.label(), field.current(&self.world.settings)),
                            Action::Prompt(PromptTarget::Settings(*field)),
                        )
                    })
                    .collect();
                // Entrenador dinámico del rival: el amistoso es opcional y la
                // competición/carrera vienen activados.
                for mode in CoachMode::ALL {
                    items.push(item(
                        format!(
                            "Entrenador rival ({}): {}",
                            mode.label(),
                            if self.coach.enabled(mode) { "sí" } else { "no" }
                        ),
                        Action::Run(Command::ToggleCoach(mode)),
                    ));
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::SaveLoad => {
                let mut items = vec![item(
                    "Guardar en nuevo slot...",
                    Action::Prompt(PromptTarget::Save),
                )];
                for slot in &self.saves {
                    items.push(item(
                        format!("Cargar {}", slot.name),
                        Action::Run(Command::LoadSave(slot.name.clone())),
                    ));
                    items.push(item(
                        format!("Borrar {}", slot.name),
                        Action::Run(Command::DeleteSave(slot.name.clone())),
                    ));
                }
                items.push(item("Actualizar lista", Action::Run(Command::RefreshSaves)));
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::TeamPicker => {
                // Los controles de búsqueda van primero: con cientos de equipos
                // filtrar es la acción principal, no un extra al final de la lista.
                let mut items = self.picker_controls();
                let ids = self.sorted_team_ids();
                if self.picker.is_active() {
                    // Con búsqueda activa se salta la jerarquía: lista plana
                    // agrupada por país y división con todos los resultados.
                    for group in picker::team_groups(&self.world, &ids) {
                        items.push(MenuItem::new(group.heading(), Action::Heading));
                        for team in &group.teams {
                            items.push(self.team_item(*team));
                        }
                    }
                } else {
                    // Flujo estilo PES: primero país, después división y al
                    // final equipo. Las selecciones son una categoría propia.
                    match self.picker_path.stage {
                        PickerStage::Country => {
                            for entry in picker::country_entries(&self.world, &ids) {
                                items.push(item(
                                    entry.label(),
                                    Action::PickerCountry(entry.scope.clone()),
                                ));
                            }
                        }
                        PickerStage::Division => {
                            let scope = self
                                .picker_path
                                .scope
                                .clone()
                                .unwrap_or(PickerScope::National);
                            for entry in picker::division_entries(&self.world, &ids, &scope) {
                                items.push(item(
                                    entry.label(),
                                    Action::PickerDivision(entry.name.clone()),
                                ));
                            }
                        }
                        PickerStage::Team => {
                            let scope = self
                                .picker_path
                                .scope
                                .clone()
                                .unwrap_or(PickerScope::National);
                            let division =
                                self.picker_path.division.clone().unwrap_or_default();
                            for team in picker::scope_teams(&self.world, &ids, &scope, &division)
                            {
                                items.push(self.team_item(team));
                            }
                        }
                    }
                }
                items.push(item("Volver", Action::Back));
                items
            }
            Screen::PlayerPicker => {
                let mut items = self.picker_controls();
                for player in self.sorted_players() {
                    let label = match self.pick_target {
                        PickTarget::CallUpNational(_) => {
                            crate::national::picker_label(&self.world, player.id)
                        }
                        _ => {
                            let team = player
                                .team
                                .map(|t| crate::text::team_short(&self.world, t))
                                .unwrap_or_else(|| "LIB".into());
                            format!(
                                "{} · {} ({}, {})",
                                team,
                                player.name,
                                player.position.short(),
                                player.overall()
                            )
                        }
                    };
                    items.push(item(label, Action::PickPlayer(player.id)));
                }
                items.push(item("Volver", Action::Back));
                items
            }
        }
    }

    /// Ítem de menú de un equipo en el selector, con la marca del modo
    /// múltiple (agregar/quitar equipos a una competición).
    fn team_item(&self, team: TeamId) -> MenuItem {
        let marker = if self.pick_target == PickTarget::CustomTeam && self.custom.has_team(team) {
            "[x] "
        } else {
            ""
        };
        let name = self
            .world
            .team(team)
            .map(|team| team.name.as_str())
            .unwrap_or("equipo");
        item(format!("{marker}{name}"), Action::PickTeam(team))
    }

    /// Migas de pan de la rama actual del selector jerárquico.
    ///
    /// Vacío si no se está en el selector o si hay una búsqueda activa (ahí la
    /// lista es plana y la jerarquía no aplica).
    pub fn picker_breadcrumb(&self) -> String {
        if self.screen != Screen::TeamPicker || self.picker.is_active() {
            String::new()
        } else {
            self.picker_path.breadcrumb()
        }
    }

    /// Cantidad de equipos alcanzables en la rama actual del selector.
    ///
    /// En el primer nivel es el total visible; al entrar a un país o división,
    /// los de esa rama. Con búsqueda activa, los resultados del filtro.
    pub fn picker_scope_count(&self) -> usize {
        if self.screen != Screen::TeamPicker {
            return 0;
        }
        let ids = self.sorted_team_ids();
        if self.picker.is_active() {
            return ids.len();
        }
        match self.picker_path.stage {
            PickerStage::Country => ids.len(),
            PickerStage::Division => self
                .picker_path
                .scope
                .as_ref()
                .map(|scope| {
                    picker::division_entries(&self.world, &ids, scope)
                        .iter()
                        .map(|division| division.teams)
                        .sum()
                })
                .unwrap_or(0),
            PickerStage::Team => self
                .picker_path
                .scope
                .as_ref()
                .map(|scope| {
                    picker::scope_teams(
                        &self.world,
                        &ids,
                        scope,
                        self.picker_path.division.as_deref().unwrap_or(""),
                    )
                    .len()
                })
                .unwrap_or(0),
        }
    }

    /// Ítems de control comunes a los selectores: buscar, ordenar y limpiar.
    fn picker_controls(&self) -> Vec<MenuItem> {
        let noun = if self.screen == Screen::PlayerPicker {
            "jugador"
        } else {
            "equipo"
        };
        let mut items = vec![
            item(
                format!("Buscar {noun}..."),
                Action::Prompt(PromptTarget::PickerSearch),
            ),
            item(
                format!("Orden: {}", self.picker.sort().label()),
                Action::Run(Command::CyclePickerSort),
            ),
        ];
        if self.picker.is_active() {
            items.push(item(
                "Limpiar búsqueda",
                Action::Run(Command::ClearPickerFilter),
            ));
        }
        items
    }

    /// Equipos visibles para el objetivo actual, filtrados y ordenados.
    fn sorted_teams(&self) -> Vec<&rb_data::Team> {
        let mut teams: Vec<&rb_data::Team> = self
            .world
            .teams
            .values()
            .filter(|team| self.team_visible_in_picker(team.id))
            .filter(|team| self.picker.accepts(&self.team_search_text(team)))
            .collect();
        match self.picker.sort() {
            PickerSort::Name => teams.sort_by_cached_key(|team| picker::normalize(&team.name)),
            PickerSort::League => teams.sort_by_cached_key(|team| {
                (
                    picker::normalize(&picker::team_league(&self.world, team.id)),
                    picker::normalize(&team.name),
                )
            }),
            PickerSort::Country => teams.sort_by_cached_key(|team| {
                (
                    picker::normalize(&team.country),
                    picker::normalize(&team.name),
                )
            }),
            PickerSort::Overall => teams.sort_by_cached_key(|team| {
                (
                    std::cmp::Reverse(crate::match_mode::team_strength(&self.world, team.id)),
                    picker::normalize(&team.name),
                )
            }),
        }
        teams
    }

    /// Equipos visibles en el selector, ya filtrados y ordenados.
    ///
    /// Es la lista plana de la que salen los grupos del menú: se expone para
    /// tests y para frontends que quieran mostrar la lista sin encabezados.
    pub fn sorted_team_ids(&self) -> Vec<TeamId> {
        self.sorted_teams().iter().map(|team| team.id).collect()
    }

    /// Jugadores visibles para el objetivo actual, filtrados y ordenados.
    fn sorted_players(&self) -> Vec<&rb_data::Player> {
        let mut players: Vec<&rb_data::Player> = self
            .world
            .players
            .values()
            .filter(|player| self.player_visible_in_picker(player))
            .filter(|player| self.picker.accepts(&self.player_search_text(player)))
            .collect();
        match self.picker.sort() {
            PickerSort::Name => {
                players.sort_by_cached_key(|player| picker::normalize(&player.name))
            }
            PickerSort::League => players.sort_by_cached_key(|player| {
                (
                    picker::normalize(&self.player_league(player)),
                    picker::normalize(&player.name),
                )
            }),
            PickerSort::Country => players.sort_by_cached_key(|player| {
                (
                    picker::normalize(&self.player_country(player)),
                    picker::normalize(&player.name),
                )
            }),
            PickerSort::Overall => players.sort_by_cached_key(|player| {
                (
                    std::cmp::Reverse(player.overall()),
                    picker::normalize(&player.name),
                )
            }),
        }
        players
    }

    /// Texto contra el que se busca un equipo: nombre, sigla, ciudad, país y liga.
    fn team_search_text(&self, team: &rb_data::Team) -> String {
        format!(
            "{} {} {} {} {} {}",
            team.name,
            team.short_name,
            team.code,
            team.city,
            team.country,
            picker::team_league(&self.world, team.id)
        )
    }

    /// Texto contra el que se busca un jugador: nombre, dorsal, posición,
    /// nacionalidad, club y liga del club.
    fn player_search_text(&self, player: &rb_data::Player) -> String {
        let team = player
            .team
            .and_then(|id| self.world.team(id))
            .map(|team| format!("{} {}", team.name, team.short_name))
            .unwrap_or_else(|| "libre".into());
        format!(
            "{} {} {} {} {} {}",
            player.name,
            player.shirt_name,
            player.position.short(),
            player.nationality,
            team,
            self.player_league(player)
        )
    }

    fn player_league(&self, player: &rb_data::Player) -> String {
        player
            .team
            .map(|team| picker::team_league(&self.world, team))
            .unwrap_or_default()
    }

    fn player_country(&self, player: &rb_data::Player) -> String {
        player
            .team
            .and_then(|team| self.world.team(team))
            .map(|team| team.country.clone())
            .filter(|country| !country.is_empty())
            .unwrap_or_else(|| player.nationality.clone())
    }

    fn team_visible_in_picker(&self, team: TeamId) -> bool {
        match self.pick_target {
            PickTarget::CompetitionTeam(competition) => self
                .world
                .competition(competition)
                .map(|c| !c.teams.contains(&team))
                .unwrap_or(true),
            PickTarget::PlayerTeam(player) => self
                .world
                .player(player)
                .map(|p| p.team != Some(team))
                .unwrap_or(true)
                // Una selección no ficha jugadores: no es destino de transferencia.
                && !rb_data::international::is_national_team(&self.world, team),
            _ => true,
        }
    }

    fn player_visible_in_picker(&self, player: &rb_data::Player) -> bool {
        match self.pick_target {
            PickTarget::SignFreeAgentToTeam(team) => {
                player.team.is_none()
                    && !rb_data::international::is_national_team(&self.world, team)
            }
            PickTarget::CallUpNational(selection) => {
                rb_data::international::player_eligible(&self.world, selection, player.id)
                    && !self
                        .world
                        .national_squad(selection)
                        .map(|squad| squad.contains(player.id))
                        .unwrap_or(false)
            }
            PickTarget::CareerTrainingPlayer => self
                .career
                .as_ref()
                .map(|career| career.squad_players(&self.world).contains(&player.id))
                .unwrap_or(false),
            _ => true,
        }
    }

    // -- búsqueda de los selectores ----------------------------------------

    /// Consulta activa del selector de equipo/jugador.
    pub fn picker_query(&self) -> &str {
        self.picker.query()
    }

    /// Cantidad de entradas del selector que pasan el filtro actual.
    ///
    /// En el selector de equipos cuenta los equipos de la rama visible: un país
    /// o una división son filas de navegación, no resultados, así que antes
    /// esta cuenta daba 0 en esos niveles. Es la misma cuenta que usa la
    /// ventana ([`AppState::picker_scope_count`]). En el selector de jugadores
    /// cuenta los jugadores que pasan el filtro.
    pub fn picker_result_count(&self) -> usize {
        if self.screen == Screen::TeamPicker {
            return self.picker_scope_count();
        }
        self.menu_items()
            .iter()
            .filter(|item| matches!(item.action, Action::PickPlayer(_)))
            .count()
    }

    /// Reemplaza la consulta del selector (prompt dedicado o frontend).
    pub fn picker_set_query(&mut self, query: &str) {
        if self.picker.set_query(query) {
            self.picker_cursor_to_first_result();
        }
    }

    /// Agrega un carácter a la consulta: filtro incremental tecla a tecla.
    ///
    /// Los frontends que reciben texto libre (ventana) pueden llamarlo por cada
    /// tecla; los que solo leen líneas usan el prompt [`PromptTarget::PickerSearch`].
    pub fn picker_push_char(&mut self, c: char) -> bool {
        if self.picker.push(c) {
            self.picker_cursor_to_first_result();
            true
        } else {
            false
        }
    }

    /// Borra el último carácter de la consulta.
    pub fn picker_pop_char(&mut self) -> bool {
        if self.picker.pop() {
            self.picker_cursor_to_first_result();
            true
        } else {
            false
        }
    }

    /// Limpia el filtro y deja el cursor arriba de todo.
    pub fn picker_clear(&mut self) -> bool {
        if self.picker.clear() {
            self.cursor = 0;
            true
        } else {
            false
        }
    }

    /// Rota el orden del selector y devuelve el criterio nuevo.
    pub fn picker_cycle_sort(&mut self) -> PickerSort {
        let sort = self.picker.cycle_sort();
        self.clamp_picker_cursor();
        sort
    }

    /// Deja el cursor en la primera entrada de la lista filtrada.
    fn picker_cursor_to_first_result(&mut self) {
        if !self.picker.is_active() {
            self.cursor = 0;
            return;
        }
        let items = self.menu_items();
        self.cursor = items
            .iter()
            .position(|item| matches!(item.action, Action::PickTeam(_) | Action::PickPlayer(_)))
            .unwrap_or(0);
    }

    fn clamp_picker_cursor(&mut self) {
        let len = self.menu_items().len();
        if len == 0 {
            self.cursor = 0;
        } else if self.cursor >= len {
            self.cursor = len - 1;
        }
    }

    // -- activación --------------------------------------------------------

    pub fn activate(&mut self) -> Outcome {
        let items = self.menu_items();
        let Some(item) = items.get(self.cursor).cloned() else {
            return Outcome::Redraw;
        };
        match item.action {
            Action::Navigate(screen) => {
                self.navigate(screen);
                Outcome::Redraw
            }
            Action::Back => {
                self.back();
                Outcome::Redraw
            }
            Action::Home => {
                self.home();
                Outcome::Redraw
            }
            Action::Quit => {
                self.quit_requested = true;
                Outcome::Quit
            }
            Action::Prompt(target) => self.begin_prompt(target),
            Action::Pick(target) => {
                self.open_picker(target);
                Outcome::Redraw
            }
            Action::OpenTeam(team) => {
                self.selected_team = Some(team);
                self.navigate(Screen::TeamEditor);
                Outcome::Redraw
            }
            Action::OpenPlayer(player) => {
                self.selected_player = Some(player);
                self.navigate(Screen::PlayerEditor);
                Outcome::Redraw
            }
            Action::OpenCompetition(competition) => {
                self.selected_competition = Some(competition);
                self.navigate(Screen::CompetitionDetail);
                Outcome::Redraw
            }
            Action::PickTeam(team) => self.pick_team(team),
            Action::PickPlayer(player) => self.pick_player(player),
            Action::PickerCountry(scope) => {
                self.picker_path.enter_scope(scope);
                self.cursor = 0;
                Outcome::Redraw
            }
            Action::PickerDivision(division) => {
                self.picker_path.enter_division(division);
                self.cursor = 0;
                Outcome::Redraw
            }
            Action::Heading => Outcome::Redraw,
            Action::Run(command) => self.run_command(command),
        }
    }

    fn open_picker(&mut self, target: PickTarget) {
        self.pick_target = target;
        // Cada apertura arranca sin filtro ni rama jerárquica; el criterio de
        // orden elegido se conserva como preferencia de la sesión.
        self.picker.clear();
        self.picker_path.reset();
        self.cursor = 0;
        match target {
            PickTarget::SignFreeAgentToTeam(_)
            | PickTarget::TrainingPlayer
            | PickTarget::CareerTrainingPlayer
            | PickTarget::CallUpNational(_) => self.navigate(Screen::PlayerPicker),
            _ => self.navigate(Screen::TeamPicker),
        }
    }

    /// Mueve un jugador a un equipo desde el editor con las reglas del juego.
    ///
    /// Una selección nunca es destino: no ficha jugadores, se usa la
    /// convocatoria ([`PickTarget::CallUpNational`]).
    pub fn transfer_to(&mut self, player: PlayerId, team: TeamId) -> Result<(), String> {
        if rb_data::international::is_national_team(&self.world, team) {
            return Err(
                "una selección nacional no ficha jugadores: usá la convocatoria".into(),
            );
        }
        self.world.transfer_player(player, Some(team))
    }

    fn pick_team(&mut self, team: TeamId) -> Outcome {
        match self.pick_target {
            PickTarget::FriendlyHome => {
                self.friendly_home = Some(team);
                self.finish_team_pick();
                self.info(format!("local: {}", text_name(&self.world, team)))
            }
            PickTarget::FriendlyAway => {
                self.friendly_away = Some(team);
                self.finish_team_pick();
                self.info(format!("visitante: {}", text_name(&self.world, team)))
            }
            PickTarget::CareerTeam => {
                self.career_team = Some(team);
                self.finish_team_pick();
                self.info(format!(
                    "equipo de carrera: {}",
                    text_name(&self.world, team)
                ))
            }
            PickTarget::LegendClub => {
                self.legend_setup.club = Some(team);
                self.finish_team_pick();
                self.info(format!(
                    "club de la leyenda: {}",
                    text_name(&self.world, team)
                ))
            }
            PickTarget::CompetitionTeam(competition) => {
                match self.world.add_team_to_competition(competition, team) {
                    Ok(()) => {
                        self.finish_team_pick();
                        self.info(format!(
                            "{} agregado a la competición",
                            text_name(&self.world, team)
                        ))
                    }
                    Err(error) => self.error(error),
                }
            }
            PickTarget::CustomTeam => {
                let added = self.custom.toggle_team(team);
                self.info(if added {
                    format!("{} agregado", text_name(&self.world, team))
                } else {
                    format!("{} quitado", text_name(&self.world, team))
                })
            }
            PickTarget::PlayerTeam(player) => match self.transfer_to(player, team) {
                Ok(()) => {
                    self.finish_team_pick();
                    self.info(format!(
                        "jugador transferido a {}",
                        text_name(&self.world, team)
                    ))
                }
                Err(error) => self.error(error),
            },
            PickTarget::LocalTeam(index) => match self.local.spec.players.get_mut(index) {
                Some(entry) => {
                    entry.team = team;
                    self.finish_team_pick();
                    self.info(format!("H{}: {}", index + 1, text_name(&self.world, team)))
                }
                None => self.error("ese humano no existe en el torneo"),
            },
            PickTarget::SignFreeAgentToTeam(_)
            | PickTarget::TrainingPlayer
            | PickTarget::CareerTrainingPlayer
            | PickTarget::CallUpNational(_)
            | PickTarget::None => Outcome::Redraw,
        }
    }

    /// Sale del selector de equipos después de elegir: descarta la rama
    /// jerárquica para que «volver» no quede a mitad de camino.
    fn finish_team_pick(&mut self) {
        self.picker_path.reset();
        self.back();
    }

    fn pick_player(&mut self, player: PlayerId) -> Outcome {
        match self.pick_target {
            PickTarget::SignFreeAgentToTeam(team) => {
                if rb_data::international::is_national_team(&self.world, team) {
                    return self.error(
                        "una selección nacional no ficha jugadores: usá la convocatoria",
                    );
                }
                match self.world.transfer_player(player, Some(team)) {
                    Ok(()) => {
                        let name = self
                            .world
                            .player(player)
                            .map(|p| p.name.clone())
                            .unwrap_or_default();
                        self.back();
                        self.info(format!(
                            "{name} fichado por {}",
                            text_name(&self.world, team)
                        ))
                    }
                    Err(error) => self.error(error),
                }
            }
            PickTarget::TrainingPlayer => {
                self.training.player = Some(player);
                self.back();
                self.info("jugador elegido para entrenar")
            }
            PickTarget::CareerTrainingPlayer => {
                let name = self
                    .world
                    .player(player)
                    .map(|footballer| footballer.name.clone())
                    .unwrap_or_else(|| format!("#{}", player.0));
                let result = match self.career.as_mut() {
                    Some(career) => career.assign_individual_training(
                        player,
                        IndividualFocus::Finishing,
                        TrainingIntensity::Normal,
                    ),
                    None => Err("no hay carrera activa".into()),
                };
                match result {
                    Ok(()) => {
                        self.back();
                        self.info(format!(
                            "{name}: plan individual asignado (Definición · Normal)"
                        ))
                    }
                    Err(error) => self.error(error),
                }
            }
            PickTarget::CallUpNational(selection) => {
                let name = self
                    .world
                    .player(player)
                    .map(|footballer| footballer.name.clone())
                    .unwrap_or_else(|| format!("#{}", player.0));
                // El tope configurado manda aunque `call_up` sólo conozca el máximo duro.
                let limit = self.world.international.config.callup_size as usize;
                let called = self
                    .world
                    .national_squad(selection)
                    .map(|squad| squad.len())
                    .unwrap_or(0);
                if called >= limit {
                    return self.error(format!(
                        "la convocatoria de {} ya tiene {called} jugadores",
                        text_name(&self.world, selection)
                    ));
                }
                match self.world.call_up(selection, player) {
                    Ok(()) => {
                        // Se queda en el selector para convocar varios seguidos.
                        self.info(format!(
                            "{name} convocado por {}",
                            text_name(&self.world, selection)
                        ))
                    }
                    Err(error) => self.error(error),
                }
            }
            _ => Outcome::Redraw,
        }
    }

    // -- alineaciones ------------------------------------------------------

    /// Alineación vigente de un equipo: la guardada o una automática.
    pub fn lineup(&self, team: TeamId) -> Lineup {
        self.lineups.get_or_auto(&self.world, team)
    }

    /// Guarda la alineación de un equipo, reparándola contra el plantel.
    pub fn set_lineup(&mut self, team: TeamId, mut lineup: Lineup) {
        let formation = crate::lineup::formation_of(&self.world, team);
        lineup.fix(&self.world, team, &formation);
        self.lineups.set(team, lineup);
    }

    /// Recalcula la alineación automática (mejor once por overall y puesto).
    pub fn auto_lineup(&mut self, team: TeamId) -> Lineup {
        self.lineups.auto(&self.world, team).clone()
    }

    /// Intercambia dos jugadores de la alineación de `team`.
    pub fn swap_lineup(&mut self, team: TeamId, a: PlayerId, b: PlayerId) -> bool {
        let formation = crate::lineup::formation_of(&self.world, team);
        let mut lineup = self.lineups.get_or_auto(&self.world, team);
        if !lineup.swap(a, b) {
            return false;
        }
        lineup.fix(&self.world, team, &formation);
        self.lineups.set(team, lineup);
        true
    }

    /// Designa capitán dentro del once titular.
    pub fn set_lineup_captain(&mut self, team: TeamId, player: PlayerId) -> bool {
        let mut lineup = self.lineups.get_or_auto(&self.world, team);
        if !lineup.set_captain(player) {
            return false;
        }
        self.lineups.set(team, lineup);
        true
    }

    /// Texto del prompt de alineación: `auto`, `cap <dorsal>` o dorsales
    /// separados por coma. La ventana intercepta esta acción y abre el editor
    /// visual; esto es lo que queda para la consola y los tests.
    fn apply_lineup_prompt(&mut self, team: TeamId, raw: &str) -> Result<String, String> {
        let text_value = raw.trim();
        let lower = text_value.to_lowercase();
        if lower == "auto" || lower == "automatica" || lower == "automática" {
            let lineup = self.auto_lineup(team);
            return Ok(format!("alineación automática: {}", lineup.summary(&self.world)));
        }
        if let Some(rest) = lower.strip_prefix("cap ") {
            let number: u32 = rest
                .trim()
                .parse()
                .map_err(|_| "el dorsal del capitán debe ser un número".to_string())?;
            let player = player_by_number(&self.world, team, number)
                .ok_or_else(|| format!("no hay dorsal {number} en el equipo"))?;
            self.set_lineup_captain(team, player);
            let lineup = self.lineup(team);
            return Ok(format!("capitán: {}", lineup.summary(&self.world)));
        }
        let numbers: Vec<u32> = text_value
            .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
            .filter(|part| !part.is_empty())
            .map(|part| {
                part.parse::<u32>()
                    .map_err(|_| format!("«{part}» no es un dorsal"))
            })
            .collect::<Result<_, _>>()?;
        if numbers.is_empty() {
            return Err("escribí dorsales, «auto» o «cap <dorsal>»".into());
        }
        let mut ids = Vec::with_capacity(numbers.len());
        for number in numbers {
            let player = player_by_number(&self.world, team, number)
                .ok_or_else(|| format!("no hay dorsal {number} en el equipo"))?;
            ids.push(player);
        }
        if ids.len() >= 11 {
            // Lista completa: define el once en orden de puestos.
            let mut lineup = self.lineup(team);
            lineup.starters = ids.into_iter().take(11).collect();
            self.set_lineup(team, lineup);
        } else {
            // Lista parcial: cada dorsal entra al once en lugar del titular más
            // débil que no sea arquero (salvo que el que entra sea arquero).
            for id in ids {
                let lineup_now = self.lineup(team);
                if lineup_now.starters.contains(&id) {
                    continue;
                }
                let new_is_gk = self
                    .world
                    .player(id)
                    .map(|player| player.position.is_goalkeeper())
                    .unwrap_or(false);
                let target = lineup_now
                    .starters
                    .iter()
                    .copied()
                    .filter(|starter| {
                        new_is_gk
                            || !self
                                .world
                                .player(*starter)
                                .map(|player| player.position.is_goalkeeper())
                                .unwrap_or(false)
                    })
                    .min_by_key(|starter| {
                        self.world
                            .player(*starter)
                            .map(|player| player.overall())
                            .unwrap_or(0)
                    })
                    .or_else(|| lineup_now.starters.last().copied());
                if let Some(target) = target {
                    self.swap_lineup(team, target, id);
                }
            }
        }
        let lineup = self.lineup(team);
        Ok(format!("alineación: {}", lineup.summary(&self.world)))
    }

    // -- prompts -----------------------------------------------------------

    pub fn begin_prompt(&mut self, target: PromptTarget) -> Outcome {
        let current = match &target {
            PromptTarget::Custom(field) => self.custom.current(*field),
            PromptTarget::Legend(field) => field.current(&self.legend_setup),
            PromptTarget::PickerSearch => self.picker.query().to_string(),
            PromptTarget::Lineup(team) => self.lineup(*team).summary(&self.world),
            _ => target.current(&self.world),
        };
        let prompt = Prompt {
            label: target.label(),
            current,
            kind: target.kind(),
            target,
        };
        self.pending_prompt = Some(prompt);
        Outcome::Prompt
    }

    pub fn cancel_prompt(&mut self) {
        self.pending_prompt = None;
    }

    /// Aplica el texto ingresado al campo pendiente. Si falla, el prompt sigue
    /// pendiente para reintentar.
    ///
    /// En el prompt de búsqueda del selector un texto vacío no cancela: limpia
    /// el filtro y cierra el prompt (así se puede volver a la lista completa).
    pub fn submit_prompt(&mut self, raw: &str) -> Result<String, String> {
        let prompt = self
            .pending_prompt
            .clone()
            .ok_or("no hay ningún campo pendiente")?;
        if raw.trim().is_empty() {
            self.pending_prompt = None;
            if prompt.target == PromptTarget::PickerSearch {
                self.picker_clear();
                let message = format!(
                    "filtro borrado · {} resultado(s)",
                    self.picker_result_count()
                );
                self.message = Some(Message::info(message.clone()));
                return Ok(message);
            }
            self.message = Some(Message::info("cancelado"));
            return Ok("cancelado".into());
        }
        match self.apply_prompt(&prompt.target, raw) {
            Ok(message) => {
                self.pending_prompt = None;
                self.message = Some(Message::ok(message.clone()));
                Ok(message)
            }
            Err(error) => {
                self.message = Some(Message::err(error.clone()));
                Err(error)
            }
        }
    }

    fn apply_prompt(&mut self, target: &PromptTarget, raw: &str) -> Result<String, String> {
        match target {
            PromptTarget::Team(team, field) => field.apply(&mut self.world, *team, raw),
            PromptTarget::Player(player, field) => field.apply(&mut self.world, *player, raw),
            PromptTarget::PlayerAttribute(player, attribute) => {
                apply_attribute(&mut self.world, *player, *attribute, raw)
            }
            PromptTarget::Competition(competition, field) => {
                field.apply(&mut self.world, *competition, raw)
            }
            PromptTarget::CompetitionRule(competition, field) => {
                field.apply(&mut self.world, *competition, raw)
            }
            PromptTarget::Custom(field) => self.custom.set_field(*field, raw),
            PromptTarget::Settings(field) => field.apply(&mut self.world.settings, raw),
            PromptTarget::NewTeam => {
                let name = crate::fields::require_text(raw)?;
                let id = {
                    let mut editor = Editor::new(&mut self.world);
                    editor.create_team(&name)
                };
                self.selected_team = Some(id);
                self.navigate(Screen::TeamEditor);
                Ok(format!("equipo «{name}» creado"))
            }
            PromptTarget::NewPlayer { team } => {
                let name = crate::fields::require_text(raw)?;
                let id = {
                    let mut editor = Editor::new(&mut self.world);
                    editor.create_player(*team, &name, rb_data::Position::Cmf)
                };
                self.selected_player = Some(id);
                self.navigate(Screen::PlayerEditor);
                Ok(format!("jugador «{name}» creado"))
            }
            PromptTarget::Legend(field) => field.apply(&mut self.legend_setup, raw),
            PromptTarget::LegendSave => {
                let path = {
                    let legend = self
                        .legend
                        .as_ref()
                        .ok_or("no hay leyenda activa para guardar")?;
                    legend.save_named(&legend::legends_dir(&self.save_dir), raw)?
                };
                self.refresh_legend_saves();
                Ok(format!("leyenda guardada en {}", path.display()))
            }
            PromptTarget::CareerSave => {
                let career = self
                    .career
                    .as_ref()
                    .ok_or("no hay carrera activa para guardar")?;
                let packed = CareerSave {
                    world: self.world.clone(),
                    career: career.clone(),
                };
                let path = packed.save_named(&crate::career::careers_dir(&self.save_dir), raw)?;
                self.refresh_career_saves();
                Ok(format!("carrera guardada en {}", path.display()))
            }
            PromptTarget::PickerSearch => {
                self.picker_set_query(raw);
                Ok(format!(
                    "{} resultado(s) · {}",
                    self.picker_result_count(),
                    self.picker.summary()
                ))
            }
            PromptTarget::Lineup(team) => self.apply_lineup_prompt(*team, raw),
            PromptTarget::ProfileReset => {
                if raw.trim().eq_ignore_ascii_case("borrar") {
                    self.reset_profile();
                    Ok("progreso local borrado".into())
                } else {
                    Err("escribí «borrar» para confirmar".into())
                }
            }
            PromptTarget::ScenarioCode => {
                let card = self
                    .scenarios
                    .accept_code(raw)
                    .map_err(|error| error.to_string())?;
                if self.screen != Screen::ScenarioDetail {
                    self.navigate(Screen::ScenarioDetail);
                }
                Ok(format!(
                    "escenario aceptado: {} · {}",
                    card.name,
                    card.spec.objective.label()
                ))
            }
            PromptTarget::Save => {
                let path = save::save_world(&self.world, &self.save_dir, raw)?;
                self.refresh_saves();
                Ok(format!("guardado en {}", path.display()))
            }
        }
    }

    // -- academia, escenarios y party --------------------------------------

    /// Rota un campo de la academia (atajo de teclado/gamepad: `forward`).
    pub fn cycle_academy(&mut self, field: AcademyField, forward: bool) -> Outcome {
        self.run_command(Command::CycleAcademy(field, if forward { 1 } else { -1 }))
    }

    /// Especificación de la sesión de academia en curso.
    pub fn academy_spec(&self) -> Option<rb_sim::TrainingSpec> {
        self.academy_session.as_ref().map(|session| session.spec())
    }

    /// Arranca la academia con la configuración elegida.
    pub fn start_academy(&mut self) -> Outcome {
        let Some(team) = self
            .friendly_home
            .or_else(|| self.world.teams.keys().next().copied())
        else {
            return self.error("el mundo no tiene equipos");
        };
        let seed = self.next_seed();
        let spec = self.academy.spec(seed);
        let player = self.training.player;
        self.academy_session = Some(rb_sim::TrainingAcademy::with_spec(
            &self.world,
            team,
            spec,
            player,
        ));
        self.academy_result = None;
        self.navigate(Screen::AcademySession);
        self.info(format!(
            "academia: {} · {} · {}",
            spec.drill.label(),
            spec.difficulty.label(),
            match spec.duration {
                Some(seconds) => format!("{} s", seconds.round() as u32),
                None => "sin reloj".into(),
            }
        ))
    }

    /// Avanza la sesión de academia; al terminar registra el resultado.
    /// Devuelve `true` si la sesión terminó con este paso.
    pub fn step_academy(&mut self, dt: f32, input: rb_sim::PlayerInput) -> bool {
        let finished = match &mut self.academy_session {
            Some(session) => {
                session.step(dt, input);
                session.is_finished()
            }
            None => false,
        };
        if finished {
            self.finish_academy();
        }
        finished
    }

    /// Termina la sesión (o la deja terminar si es arena libre), guarda la
    /// medalla y las estrellas en el perfil y muestra el resultado.
    pub fn finish_academy(&mut self) -> Outcome {
        let Some(mut session) = self.academy_session.take() else {
            return self.error("no hay sesión de academia");
        };
        if !session.is_finished() {
            session.finish();
        }
        let result = session.result();
        self.finish_academy_with_result(result)
    }

    /// Cierra la academia con un resultado ya calculado (la sesión jugada en
    /// la ventana), lo registra en el perfil y muestra la pantalla de resultado.
    ///
    /// Es el mismo cierre que [`AppState::finish_academy`] pero sin depender de
    /// la sesión interna: la ventana juega el ejercicio con el mismo motor y
    /// entrega su resultado.
    pub fn finish_academy_with_result(&mut self, result: rb_sim::TrainingResult) -> Outcome {
        self.academy_session = None;
        let setup = self.academy.clone();
        let summary = setup.register_result(&mut self.profile, result);
        self.profile_dirty = true;
        let medal = summary.medal.map(|medal| medal.label()).unwrap_or("sin medalla");
        self.academy_result = Some(summary);
        self.navigate(Screen::AcademyResult);
        self.info(format!(
            "resultado: {} puntos · {} · {} estrella(s)",
            summary.score, medal, summary.stars
        ))
    }

    /// Abre el detalle de un escenario del catálogo.
    pub fn open_scenario(&mut self, index: usize) -> Outcome {
        self.scenarios.set_cursor(index);
        self.navigate(Screen::ScenarioDetail);
        Outcome::Redraw
    }

    /// Arranca el escenario elegido con los equipos del amistoso.
    pub fn play_scenario(&mut self) -> Outcome {
        let (Some(home), Some(away)) = (self.friendly_home, self.friendly_away) else {
            return self.error("elegí local y visitante en el amistoso");
        };
        if home == away {
            return self.error("local y visitante deben ser distintos");
        }
        match self.scenarios.build_match(&self.world, home, away) {
            Ok(scenario) => {
                self.scenario_match = Some(scenario);
                self.scenario_outcome = None;
                self.navigate(Screen::ScenarioMatch);
                self.info("escenario iniciado")
            }
            Err(error) => self.error(error),
        }
    }

    /// Simula el escenario en curso hasta el final y evalúa el resultado.
    pub fn simulate_scenario(&mut self) -> Outcome {
        let Some(scenario) = &mut self.scenario_match else {
            return self.error("no hay escenario en curso");
        };
        scenario.simulate_to_end();
        self.finish_scenario()
    }

    /// Evalúa el escenario en curso contra su objetivo, guarda el récord y
    /// muestra el resultado. Es el paso que también usan los tests.
    pub fn finish_scenario(&mut self) -> Outcome {
        let Some(scenario) = self.scenario_match.take() else {
            return self.error("no hay escenario en curso");
        };
        let outcome = scenario.evaluate();
        let id = scenario.card_id().to_string();
        let name = self
            .scenarios
            .selected()
            .filter(|card| card.id == id)
            .map(|card| card.name.clone())
            .unwrap_or_else(|| id.clone());
        self.profile.record_scenario_outcome(
            &id,
            outcome.stars as u32,
            outcome.stars,
            outcome.achieved,
        );
        self.profile_dirty = true;
        self.scenario_outcome = Some(outcome);
        self.navigate(Screen::ScenarioResult);
        self.info(format!(
            "{name}: {} estrella(s) · {}-{}",
            outcome.stars, outcome.final_score.home_goals, outcome.final_score.away_goals
        ))
    }

    /// Rota una regla party del amistoso.
    pub fn cycle_party_rule(&mut self, rule: PartyRule) -> Outcome {
        self.run_command(Command::CyclePartyRule(rule))
    }

    /// Sortea local y visitante del amistoso.
    pub fn randomize_friendly_teams(&mut self) -> Outcome {
        let seed = self.next_seed();
        match crate::party::random_teams(&self.world, seed) {
            Some((home, away)) => {
                self.friendly_home = Some(home);
                self.friendly_away = Some(away);
                self.party.clear_series();
                self.info(format!(
                    "sorteo: {} vs {}",
                    text_name(&self.world, home),
                    text_name(&self.world, away)
                ))
            }
            None => self.error("no hay equipos suficientes para sortear"),
        }
    }

    /// Registra el marcador en la serie party en curso.
    pub fn record_party_result(
        &mut self,
        home_goals: u8,
        away_goals: u8,
    ) -> Result<String, String> {
        let (Some(home), Some(away)) = (self.friendly_home, self.friendly_away) else {
            return Err("elegí local y visitante".into());
        };
        let update = self.party.record_result(home_goals, away_goals)?;
        Ok(update.line(&self.world, home, away))
    }

    /// Prepara el amistoso que se juega en la ventana: valida los equipos,
    /// aplica el sorteo de equipos de las reglas party y arma la serie si
    /// corresponde.
    ///
    /// Devuelve los equipos que juegan (el sorteo puede cambiarlos) y los
    /// modificadores de reglas/balón que el motor debe aplicar. Es la misma
    /// preparación que hace el amistoso simulado (`Command::PlayFriendly`), así
    /// las reglas party valen también en el partido jugable.
    pub fn prepare_friendly_window(
        &mut self,
        seed: u64,
    ) -> Result<(TeamId, TeamId, rb_sim::MatchModifiers), String> {
        let (Some(mut home), Some(mut away)) = (self.friendly_home, self.friendly_away) else {
            return Err("elegí local y visitante".into());
        };
        if home == away {
            return Err("local y visitante deben ser distintos".into());
        }
        // El sorteo party elige los equipos del partido y los deja fijados en
        // la pantalla del amistoso.
        if self.party.rules.random_teams {
            if let Some((drawn_home, drawn_away)) = crate::party::random_teams(&self.world, seed) {
                home = drawn_home;
                away = drawn_away;
                self.friendly_home = Some(home);
                self.friendly_away = Some(away);
            }
        }
        if let Err(error) = self.party.ensure_series(home, away, seed) {
            self.message = Some(Message::err(format!("serie: {error}")));
        }
        Ok((home, away, self.party.rules.modifiers()))
    }

    /// Cierra el amistoso jugado en la ventana: si hay serie activa suma el
    /// resultado. Devuelve la línea de la serie para mostrar en el resultado
    /// (o el motivo si un empate no define ganador).
    pub fn finish_friendly_window(
        &mut self,
        home: TeamId,
        away: TeamId,
        home_goals: u8,
        away_goals: u8,
    ) -> Option<String> {
        self.party.series.as_ref()?;
        Some(match self.party.record_result(home_goals, away_goals) {
            Ok(update) => update.line(&self.world, home, away),
            Err(error) => format!("serie: {error}"),
        })
    }

    // -- comandos ----------------------------------------------------------

    /// Ejecuta una acción de carrera que necesita el mundo y devuelve la
    /// carrera al estado (aunque la acción falle).
    fn run_career<T>(
        &mut self,
        action: impl FnOnce(&mut Career, &mut World) -> Result<T, String>,
    ) -> Result<T, String> {
        let Some(mut career) = self.career.take() else {
            return Err("no hay carrera activa".into());
        };
        let result = action(&mut career, &mut self.world);
        self.career = Some(career);
        result
    }

    fn run_command(&mut self, command: Command) -> Outcome {
        match command {
            Command::CycleMatchMode => {
                self.multiplayer.cycle_mode();
                self.info(format!("modo: {}", self.multiplayer.mode().label()))
            }
            Command::CycleFriendlyFormat => {
                self.friendly_format = if self.friendly_format.is_small_sided() {
                    rb_sim::MatchFormat::ElevenASide
                } else {
                    rb_sim::MatchFormat::rush()
                };
                self.info(format!("formato: {}", format_label(self.friendly_format)))
            }
            Command::CycleSlotDevice(slot) => match self.multiplayer.cycle_device(slot) {
                Some(device) => self.info(format!("P{}: {}", slot + 1, device.label())),
                None => self.error("no hay otro dispositivo libre para esa ranura"),
            },
            Command::OpenPadMapping => {
                self.pad_mapping_open = true;
                Outcome::Redraw
            }
            Command::PlayFriendly => {
                let (Some(mut home), Some(mut away)) = (self.friendly_home, self.friendly_away)
                else {
                    return self.error("elegí local y visitante");
                };
                if home == away {
                    return self.error("local y visitante deben ser distintos");
                }
                let seed = self.next_seed();
                // El sorteo party elige los equipos del partido y los deja
                // fijados en la pantalla del amistoso.
                if self.party.rules.random_teams {
                    if let Some((drawn_home, drawn_away)) =
                        crate::party::random_teams(&self.world, seed)
                    {
                        home = drawn_home;
                        away = drawn_away;
                        self.friendly_home = Some(home);
                        self.friendly_away = Some(away);
                    }
                }
                let mut notes: Vec<String> = Vec::new();
                if let Err(error) = self.party.ensure_series(home, away, seed) {
                    notes.push(format!("serie: {error}"));
                }
                let mut rules = CompetitionRules::standard();
                rules.match_minutes = self.world.settings.half_minutes.saturating_mul(2).max(2);
                let modifiers = self.party.rules.modifiers();
                let format = self.friendly_format;
                let report = simulate_match_with_format(
                    &self.world,
                    home,
                    away,
                    &rules,
                    seed,
                    modifiers,
                    format,
                );
                self.record_friendly_result(report.home_goals, report.away_goals);
                if self.party.series.is_some() {
                    match self.party.record_result(report.home_goals, report.away_goals) {
                        Ok(update) => notes.push(update.line(&self.world, home, away)),
                        Err(error) => notes.push(format!("serie: {error}")),
                    }
                }
                self.last_match = Some(report);
                self.navigate(Screen::MatchResult);
                let mode = format_label(format);
                if notes.is_empty() {
                    self.info(format!("amistoso {mode} jugado"))
                } else {
                    self.info(format!("amistoso {mode} jugado · {}", notes.join(" · ")))
                }
            }
            Command::PlayCompetition(competition) => {
                let seed = self.next_seed();
                match play_competition(&self.world, competition, seed) {
                    Ok(outcome) => {
                        let champion = outcome.champion_name(&self.world);
                        let name = self
                            .world
                            .competition(competition)
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| format!("Competición #{}", competition.0));
                        let matches = outcome.matches_played as u32;
                        self.last_competition = Some(outcome);
                        self.selected_competition = Some(competition);
                        self.record_scenario_result(&name, matches, true);
                        self.navigate(Screen::CompetitionResult);
                        self.info(format!("campeón: {champion}"))
                    }
                    Err(error) => self.error(error),
                }
            }
            Command::DeleteTeam(team) => {
                if self.world.remove_team(team).is_some() {
                    self.selected_team = None;
                    self.back();
                    self.info("equipo eliminado")
                } else {
                    self.error("equipo inexistente")
                }
            }
            Command::DeletePlayer(player) => {
                if self.world.remove_player(player).is_some() {
                    self.selected_player = None;
                    // La baja limpia convocatorias (en rb-data) y alineaciones.
                    crate::national::prune_world_lineups(&mut self.lineups, &self.world);
                    self.back();
                    self.info("jugador eliminado")
                } else {
                    self.error("jugador inexistente")
                }
            }
            Command::ReleasePlayer(player) => match self.world.transfer_player(player, None) {
                Ok(()) => self.info("jugador dejado libre"),
                Err(error) => self.error(error),
            },
            Command::DeleteCompetition(competition) => {
                if self.world.remove_competition(competition).is_some() {
                    self.selected_competition = None;
                    self.back();
                    self.info("competición eliminada")
                } else {
                    self.error("competición inexistente")
                }
            }
            Command::AddAllTeamsToCompetition(competition) => {
                let teams: Vec<TeamId> = self.world.teams.keys().copied().collect();
                let mut added = 0;
                for team in teams {
                    if self
                        .world
                        .add_team_to_competition(competition, team)
                        .is_ok()
                    {
                        added += 1;
                    }
                }
                self.info(format!("{added} equipos agregados"))
            }
            Command::RemoveTeamFromCompetition(competition, team) => {
                match self.world.remove_team_from_competition(competition, team) {
                    Ok(()) => self.info("equipo quitado de la competición"),
                    Err(error) => self.error(error),
                }
            }
            Command::AddAllTeamsToCustom => {
                let teams: Vec<TeamId> = self.world.teams.keys().copied().collect();
                let before = self.custom.spec.teams.len();
                self.custom.add_all(teams);
                self.info(format!(
                    "equipos: {} (antes {before})",
                    self.custom.spec.teams.len()
                ))
            }
            Command::ClearCustomTeams => {
                self.custom.clear_teams();
                self.info("lista de equipos vaciada")
            }
            Command::CommitCustomCompetition => match self.custom.commit(&mut self.world) {
                Ok(id) => {
                    self.selected_competition = Some(id);
                    self.navigate(Screen::CompetitionDetail);
                    self.info(format!("competición creada (#{})", id.0))
                }
                Err(error) => self.error(error),
            },
            Command::NewCustomCompetition => {
                self.custom = CustomCompetitionDraft::new();
                self.navigate(Screen::CustomCompetitionEditor);
                self.info("definí el nombre, los equipos y el formato")
            }
            Command::NewLeague => {
                let count = self.world.competitions.len() + 1;
                let id = {
                    let mut editor = Editor::new(&mut self.world);
                    editor
                        .create_competition(&format!("Liga Nueva {count}"), CompetitionKind::League)
                };
                self.selected_competition = Some(id);
                self.navigate(Screen::CompetitionDetail);
                self.info(format!("liga creada (#{})", id.0))
            }
            Command::NewCup => {
                let count = self.world.competitions.len() + 1;
                let id = {
                    let mut editor = Editor::new(&mut self.world);
                    editor.create_competition(&format!("Copa Nueva {count}"), CompetitionKind::Cup)
                };
                self.selected_competition = Some(id);
                self.navigate(Screen::CompetitionDetail);
                self.info(format!("copa creada (#{})", id.0))
            }
            Command::StartCareer => {
                let Some(team) = self
                    .career_team
                    .or_else(|| self.world.teams.keys().next().copied())
                else {
                    return self.error("no hay equipos en el mundo");
                };
                let seed = self.next_seed();
                // Las selecciones y sus competiciones deben existir antes de
                // armar la temporada de la carrera.
                self.world.ensure_international();
                crate::national::ensure_ai_callups(&mut self.world);
                match Career::new(&self.world, team, seed) {
                    Ok(career) => {
                        self.career = Some(career);
                        self.navigate(Screen::CareerHub);
                        self.info("carrera iniciada")
                    }
                    Err(error) => self.error(error),
                }
            }
            Command::AdvanceCareerRound => {
                self.advance_career_round_with(None)
            }
            Command::SimulateCareerSeason => {
                let Some(mut career) = self.career.take() else {
                    return self.error("no hay carrera activa");
                };
                let seed = self.next_seed();
                let message = match career.simulate_rest(&mut self.world, seed) {
                    Ok(played) => {
                        let position = career.position(&self.world);
                        format!("temporada simulada · {played} partidos · puesto {position}")
                    }
                    Err(error) => {
                        self.career = Some(career);
                        return self.error(error);
                    }
                };
                self.career = Some(career);
                self.info(message)
            }
            Command::NewCareerSeason => {
                let Some(mut career) = self.career.take() else {
                    return self.error("no hay carrera activa");
                };
                let message = match career.next_season(&mut self.world) {
                    Ok(()) => match career.last_review() {
                        Some(review) => {
                            format!("nueva temporada {} · {}", career.season, review.summary())
                        }
                        None => format!("nueva temporada: {}", career.season),
                    },
                    Err(error) => {
                        self.career = Some(career);
                        return self.error(error);
                    }
                };
                // Los retiros pudieron vaciar convocatorias: se poda la
                // alineación de las selecciones contra la lista nueva.
                crate::national::prune_world_lineups(&mut self.lineups, &self.world);
                self.career = Some(career);
                self.info(message)
            }
            Command::SignCareerTarget(player) => {
                let Some(mut career) = self.career.take() else {
                    return self.error("no hay carrera activa");
                };
                let result = career.sign_player(&mut self.world, player);
                self.career = Some(career);
                match result {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::SellCareerPlayer(player) => {
                let Some(mut career) = self.career.take() else {
                    return self.error("no hay carrera activa");
                };
                let result = career.sell_player(&mut self.world, player);
                self.career = Some(career);
                match result {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::RenewCareerContract(player) => {
                let Some(mut career) = self.career.take() else {
                    return self.error("no hay carrera activa");
                };
                let result = career.renew_contract(&mut self.world, player);
                self.career = Some(career);
                match result {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::AcceptCareerOffer(index) => {
                match self.run_career(|career, world| career.accept_incoming_offer(world, index)) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::RejectCareerOffer(index) => {
                match self.run_career(|career, _| career.reject_incoming_offer(index)) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::CounterCareerOffer(index) => {
                match self.run_career(|career, world| career.counter_incoming_offer(world, index)) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::NegotiateCareerTransfer(player) => {
                match self.run_career(|career, world| career.negotiate_transfer(world, player)) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::AcceptCareerTransferCounter(player) => {
                match self.run_career(|career, world| career.accept_pending_transfer(world, player))
                {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::RequestCareerLoan(player) => {
                match self.run_career(|career, world| career.request_loan(world, player)) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::NegotiateCareerRenewal(player) => {
                match self.run_career(|career, world| career.negotiate_renewal(world, player)) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::AcceptCareerRenewal(player) => {
                match self.run_career(|career, world| career.accept_renewal_demand(world, player)) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::RenewManagerContract => {
                let Some(mut career) = self.career.take() else {
                    return self.error("no hay carrera activa");
                };
                let result = career.renew_manager_contract();
                self.career = Some(career);
                match result {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::AcceptCareerJob(index) => {
                let Some(mut career) = self.career.take() else {
                    return self.error("no hay carrera activa");
                };
                let result = career.accept_job_offer(&mut self.world, index);
                self.career = Some(career);
                match result {
                    Ok(message) => {
                        self.navigate(Screen::CareerHub);
                        self.info(message)
                    }
                    Err(error) => self.error(error),
                }
            }
            Command::DeclineCareerJobs => {
                if let Some(career) = &mut self.career {
                    career.decline_job_offers();
                }
                self.info("seguís en el club")
            }
            Command::CycleCareerTraining => {
                let Some(career) = &mut self.career else {
                    return self.error("no hay carrera activa");
                };
                match career.cycle_training_focus() {
                    Some(focus) => self.info(format!("enfoque semanal: {}", focus.label())),
                    None => self.info("enfoque semanal desactivado"),
                }
            }
            Command::CycleIndividualFocus(player) => {
                let result = self
                    .career
                    .as_mut()
                    .and_then(|career| career.cycle_individual_focus(player));
                match result {
                    Some(focus) => self.info(format!("foco individual: {}", focus.label())),
                    None => self.error("ese jugador no tiene plan individual"),
                }
            }
            Command::CycleIndividualIntensity(player) => {
                let result = self
                    .career
                    .as_mut()
                    .and_then(|career| career.cycle_individual_intensity(player));
                match result {
                    Some(intensity) => self.info(format!(
                        "intensidad: {} · {}",
                        intensity.label(),
                        intensity.description()
                    )),
                    None => self.error("ese jugador no tiene plan individual"),
                }
            }
            Command::CycleIndividualAbility(player) => {
                let result = self
                    .career
                    .as_mut()
                    .and_then(|career| career.cycle_individual_ability(player));
                match result {
                    Some(ability) => self.info(format!("habilidad objetivo: {}", ability.label())),
                    None => self.error("ese jugador no tiene plan individual"),
                }
            }
            Command::CancelIndividualTraining(player) => {
                let cancelled = self
                    .career
                    .as_mut()
                    .map(|career| career.cancel_individual_training(player))
                    .unwrap_or(false);
                if cancelled {
                    self.info("plan individual cancelado")
                } else {
                    self.error("ese jugador no tiene plan individual")
                }
            }
            Command::ClearCompletedIndividualTraining => {
                let removed = self
                    .career
                    .as_mut()
                    .map(|career| career.clear_completed_individual_training())
                    .unwrap_or(0);
                self.info(format!("{removed} plan(es) completado(s) quitado(s)"))
            }
            Command::CareerTalk(tone, venue) => {
                match self.run_career(|career, world| career.hold_talk(world, tone, venue)) {
                    Ok(outcome) => self.info(outcome.text),
                    Err(error) => self.error(error),
                }
            }
            Command::AcceptNationalOffer(index) => {
                let Some(mut career) = self.career.take() else {
                    return self.error("no hay carrera activa");
                };
                let result = career.accept_national_offer(&mut self.world, index);
                let national = career.national_team;
                self.career = Some(career);
                match result {
                    Ok(message) => {
                        if let Some(national) = national {
                            crate::national::prune_lineup(
                                &mut self.lineups,
                                &self.world,
                                national,
                            );
                        }
                        self.info(message)
                    }
                    Err(error) => self.error(error),
                }
            }
            Command::DeclineNationalOffers => {
                if let Some(career) = &mut self.career {
                    career.decline_national_offers();
                }
                self.info("ofertas de selección descartadas")
            }
            Command::AutoCallUp(selection) => {
                match crate::national::auto_callup(&mut self.world, selection) {
                    Ok(count) => {
                        crate::national::prune_lineup(
                            &mut self.lineups,
                            &self.world,
                            selection,
                        );
                        self.info(format!("{count} jugadores convocados"))
                    }
                    Err(error) => self.error(error),
                }
            }
            Command::RemoveCallUp(selection, player) => {
                match crate::national::remove_callup(
                    &mut self.world,
                    &mut self.lineups,
                    selection,
                    player,
                ) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::ConfirmNationalSquad(selection) => {
                match crate::national::confirm_callup(&mut self.world, selection) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::EndCareer => {
                self.career = None;
                self.home();
                self.info("carrera terminada")
            }
            Command::StartLegend => {
                let seed = self.next_seed();
                match LegendCareer::new(&self.world, &self.legend_setup, seed) {
                    Ok(legend) => {
                        self.legend = Some(legend);
                        self.navigate(Screen::LegendHub);
                        self.info("leyenda iniciada · jugá la primera fecha")
                    }
                    Err(error) => self.error(error),
                }
            }
            Command::AdvanceLegendRound => self.advance_legend(false),
            Command::SimulateLegendSeason => self.advance_legend(true),
            Command::NewLegendSeason => self.move_legend_club(None),
            Command::AcceptLegendOffer(index) => self.move_legend_club(Some(index)),
            Command::StayLegendClub => self.move_legend_club(None),
            Command::RenewLegendContract => {
                let Some(mut legend) = self.legend.take() else {
                    return self.error("no hay leyenda activa");
                };
                let result = legend.renew_contract();
                self.legend = Some(legend);
                match result {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::RetireLegend => {
                let Some(mut legend) = self.legend.take() else {
                    return self.error("no hay leyenda activa");
                };
                legend.retire();
                let summary = legend.summary.clone();
                self.legend = Some(legend);
                match summary {
                    Some(summary) => self.info(format!(
                        "leyenda retirada · {} temporadas · {} partidos · {} goles · calif. {:.1}",
                        summary.seasons,
                        summary.stats.matches,
                        summary.stats.goals,
                        summary.stats.average_rating()
                    )),
                    None => self.info("leyenda retirada"),
                }
            }
            Command::ResetLegend => {
                self.legend = None;
                self.legend_setup = LegendSetup::default();
                self.legend_setup.club = self.world.teams.keys().next().copied();
                self.navigate(Screen::LegendSetup);
                self.info("creá una nueva leyenda")
            }
            Command::LoadLegend(name) => {
                let path = legend::legends_dir(&self.save_dir)
                    .join(format!("{}.json", save::sanitize_name(&name)));
                match LegendCareer::load(&path) {
                    Ok(legend) => {
                        self.legend = Some(legend);
                        self.navigate(Screen::LegendHub);
                        self.info(format!("leyenda «{name}» cargada"))
                    }
                    Err(error) => self.error(error),
                }
            }
            Command::LoadCareer(name) => {
                let path = crate::career::careers_dir(&self.save_dir)
                    .join(format!("{}.json", save::sanitize_name(&name)));
                match CareerSave::load(&path) {
                    Ok(packed) => {
                        self.world = packed.world;
                        self.career = Some(packed.career);
                        self.navigate(Screen::CareerHub);
                        self.info(format!("carrera «{name}» cargada"))
                    }
                    Err(error) => self.error(error),
                }
            }
            Command::RunTraining(drill) => {
                if self.training.player.is_none() {
                    return self.error("elegí un jugador antes de entrenar");
                }
                self.training.start(drill);
                self.navigate(Screen::TrainingSession);
                self.info(format!("ejercicio: {}", drill.label()))
            }
            Command::TrainingAttempt => {
                let player = self
                    .training
                    .player
                    .and_then(|id| self.world.player(id).cloned());
                let drill = self.training.drill.label().to_string();
                let attempt = self.training.attempt(player.as_ref());
                self.record_training_result(&drill, attempt.points, attempt.success);
                self.info(format!(
                    "{} +{} pts (total {})",
                    attempt.text, attempt.points, self.training.score
                ))
            }
            Command::ResetTraining => {
                self.training.reset();
                self.info("sesión reiniciada")
            }
            Command::CycleAcademy(field, delta) => {
                self.academy.cycle(field, delta >= 0);
                self.info(format!("{}: {}", field.label(), self.academy.value(field)))
            }
            Command::StartAcademy => self.start_academy(),
            Command::FinishAcademy => self.finish_academy(),
            Command::RestartAcademy => match &mut self.academy_session {
                Some(session) => {
                    session.restart();
                    self.info("sesión de academia reiniciada")
                }
                None => self.error("no hay sesión de academia"),
            },
            Command::OpenScenario(index) => {
                self.scenarios.set_cursor(index);
                self.navigate(Screen::ScenarioDetail);
                Outcome::Redraw
            }
            Command::PlayScenario => self.play_scenario(),
            Command::SimulateScenario => self.simulate_scenario(),
            Command::CyclePartyRule(rule) => {
                self.party.rules.cycle(rule);
                if rule == PartyRule::Series {
                    // Cambiar el formato arranca la serie de nuevo.
                    self.party.clear_series();
                }
                self.info(format!(
                    "{}: {}",
                    rule.label(),
                    self.party.rules.value(rule)
                ))
            }
            Command::RandomizeFriendlyTeams => self.randomize_friendly_teams(),
            Command::ResetPartySeries => {
                self.party.reset_series();
                self.info("serie reiniciada")
            }
            Command::ValidateWorld => {
                let problems = self.world.validate();
                if problems.is_empty() {
                    self.info("el mundo es válido")
                } else {
                    self.error(format!(
                        "{} problemas: {}",
                        problems.len(),
                        problems.join("; ")
                    ))
                }
            }
            Command::LoadSave(name) => match save::load_world(&self.save_dir, &name) {
                Ok(world) => {
                    self.world = world;
                    self.career = None;
                    self.selected_team = None;
                    self.selected_player = None;
                    self.selected_competition = None;
                    self.home();
                    self.info(format!("partida «{name}» cargada"))
                }
                Err(error) => self.error(error),
            },
            Command::DeleteSave(name) => match save::delete_save(&self.save_dir, &name) {
                Ok(()) => {
                    self.refresh_saves();
                    self.info(format!("partida «{name}» borrada"))
                }
                Err(error) => self.error(error),
            },
            Command::RefreshSaves => {
                self.refresh_saves();
                self.info(format!("{} partidas en disco", self.saves.len()))
            }
            Command::CyclePickerSort => {
                let sort = self.picker_cycle_sort();
                self.info(format!("orden: {}", sort.label()))
            }
            Command::ClearPickerFilter => {
                if self.picker_clear() {
                    self.info("filtro borrado")
                } else {
                    self.info("no hay filtro activo")
                }
            }
            Command::ToggleCoach(mode) => {
                let enabled = self.coach.toggle(mode);
                self.info(format!(
                    "entrenador rival en {}: {}",
                    mode.label(),
                    if enabled { "activado" } else { "desactivado" }
                ))
            }
            Command::DraftCycleCompetition(direction) => {
                self.draft.cycle_competition(&self.world, direction);
                self.info(format!(
                    "liga de origen: {}",
                    self.draft.competition_label(&self.world)
                ))
            }
            Command::DraftCycleLevel(min, direction) => {
                self.draft.cycle_level(min, direction);
                self.info(format!(
                    "nivel del pool: {}..{}",
                    self.draft.spec.pool_filter.min_level, self.draft.spec.pool_filter.max_level
                ))
            }
            Command::DraftCycleBudget => {
                self.draft.cycle_budget();
                self.info(format!(
                    "presupuesto por equipo: {}",
                    match self.draft.spec.pool_filter.budget {
                        0 => "sin tope".to_string(),
                        budget => budget.to_string(),
                    }
                ))
            }
            Command::DraftCycleFormation => {
                self.draft.cycle_formation();
                self.info(format!(
                    "formación: {}",
                    formation_label(self.draft.spec.formation.line_counts())
                ))
            }
            Command::DraftToggleHumanFirst => {
                self.draft.spec.human_first = !self.draft.spec.human_first;
                self.info(format!(
                    "elige primero: {}",
                    if self.draft.spec.human_first {
                        "humano"
                    } else {
                        "IA"
                    }
                ))
            }
            Command::DraftStart => {
                let seed = self.next_seed();
                match self.draft.start(&self.world, seed) {
                    Ok(message) => {
                        self.navigate(Screen::DraftBoard);
                        self.info(message)
                    }
                    Err(error) => self.error(error),
                }
            }
            Command::DraftLoad => match self.draft.load(&self.save_dir) {
                Ok(message) => {
                    self.navigate(Screen::DraftBoard);
                    self.info(message)
                }
                Err(error) => self.error(error),
            },
            Command::DraftPick(player) => match self.draft.pick(player) {
                Ok(message) => self.info(message),
                Err(error) => self.error(error),
            },
            Command::DraftBestPick => match self.draft.pick_best() {
                Ok(message) => self.info(message),
                Err(error) => self.error(error),
            },
            Command::DraftCyclePositionFilter => {
                self.draft.cycle_position_filter();
                self.info(format!("filtro: {}", self.draft.position_filter_label()))
            }
            Command::DraftSave => match self.draft.save(&self.save_dir) {
                Ok(path) => self.info(format!("draft guardado en {}", path.display())),
                Err(error) => self.error(error),
            },
            Command::DraftBuildTournament(teams) => match self.draft.build_tournament(teams) {
                Ok(message) => {
                    self.navigate(Screen::DraftTournament);
                    self.info(message)
                }
                Err(error) => self.error(error),
            },
            Command::DraftPlayTournament => {
                let seed = self.next_seed();
                match self.draft.play_tournament_round(seed) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::DraftSimulateTournament => {
                let seed = self.next_seed();
                match self.draft.simulate_tournament(seed) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::LadderStart => {
                let seed = self.next_seed();
                match self.ladder.start(&self.world, self.friendly_home, seed) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::LadderPlayNext => match self.ladder.play_next(&self.world) {
                Ok(message) => self.info(message),
                Err(error) => self.error(error),
            },
            Command::LadderCloseSeason => match self.ladder.close_season() {
                Ok(message) => self.info(message),
                Err(error) => self.error(error),
            },
            Command::LadderSave => match self.ladder.save(&self.save_dir) {
                Ok(path) => self.info(format!("escalera guardada en {}", path.display())),
                Err(error) => self.error(error),
            },
            Command::LadderLoad => match self.ladder.load(&self.save_dir) {
                Ok(message) => self.info(message),
                Err(error) => self.error(error),
            },
            Command::LocalCycleFormat => {
                self.local.cycle_format();
                self.info(format!("formato: {}", self.local.spec.format.label()))
            }
            Command::LocalCycleHumans(delta) => {
                self.local.cycle_humans(&self.world, delta);
                self.info(format!("humanos: {}", self.local.spec.human_count()))
            }
            Command::LocalCycleAiFill => {
                self.local.cycle_ai_fill();
                self.info(format!(
                    "completar con IA: {}",
                    if self.local.spec.ai_fill { "sí" } else { "no" }
                ))
            }
            Command::LocalCycleLegs => {
                self.local.cycle_legs();
                self.info(format!("partidos por cruce: {}", self.local.spec.legs))
            }
            Command::LocalStart => match self.local.start(&self.world) {
                Ok(message) => {
                    self.navigate(Screen::LocalTable);
                    self.info(message)
                }
                Err(error) => self.error(error),
            },
            Command::LocalPlayNext => {
                let seed = self.next_seed();
                match self.local.play_next(&self.world, seed) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::LocalPlayRound => {
                let seed = self.next_seed();
                match self.local.play_round(&self.world, seed) {
                    Ok(message) => self.info(message),
                    Err(error) => self.error(error),
                }
            }
            Command::LocalSave => match self.local.save(&self.save_dir) {
                Ok(path) => self.info(format!("torneo guardado en {}", path.display())),
                Err(error) => self.error(error),
            },
            Command::LocalLoad => match self.local.load(&self.save_dir) {
                Ok(message) => {
                    self.navigate(Screen::LocalTable);
                    self.info(message)
                }
                Err(error) => self.error(error),
            },
        }
    }

    /// Avanza una fecha de la carrera. Si `played` trae el resultado del
    /// partido del equipo propio jugado en la ventana, se registra tal cual;
    /// el resto de la fecha se simula igual.
    pub fn advance_career_round_with(&mut self, played: Option<rb_comp::MatchResult>) -> Outcome {
        let team = self.career.as_ref().map(|career| career.team);
        self.advance_career_round_with_team(team.zip(played))
    }

    /// Como [`AppState::advance_career_round_with`], pero el resultado jugado
    /// en la ventana puede ser del club **o** de la selección dirigida. `team`
    /// identifica cuál de los dos jugó.
    pub fn advance_career_round_with_team(
        &mut self,
        played: Option<(TeamId, rb_comp::MatchResult)>,
    ) -> Outcome {
        self.advance_career_round_with_team_and_injuries(played, &[])
    }

    /// Como [`AppState::advance_career_round_with_team`], pero con las lesiones
    /// que dejó el partido jugado en la ventana: se registran en el parte
    /// médico de la carrera al cerrar la fecha.
    pub fn advance_career_round_with_team_and_injuries(
        &mut self,
        played: Option<(TeamId, rb_comp::MatchResult)>,
        injuries: &[rb_sim::MatchInjury],
    ) -> Outcome {
        let Some(mut career) = self.career.take() else {
            return self.error("no hay carrera activa");
        };
        let seed = self.next_seed();
        let injected = played.and_then(|(team, result)| {
            career
                .fixture_for(team)
                .map(|(competition, index, _)| crate::national::InjectedResult {
                    team,
                    competition,
                    index,
                    result,
                })
        });
        let message = match career.play_next_round_with_window_result_and_injuries(
            &mut self.world,
            seed,
            &self.gameplans,
            self.coach,
            injected,
            injuries,
        ) {
            Ok(matches) => {
                let position = career.position(&self.world) as u32;
                if let Some(played) = matches
                    .iter()
                    .find(|m| m.home == career.team || m.away == career.team)
                {
                    let (goals_for, goals_against) = if played.home == career.team {
                        (played.home_goals, played.away_goals)
                    } else {
                        (played.away_goals, played.home_goals)
                    };
                    self.record_ladder_result(
                        position,
                        goals_for,
                        goals_against,
                        career.finished && position == 1,
                    );
                }
                let summary = matches
                    .iter()
                    .find(|m| m.home == career.team || m.away == career.team)
                    .map(|m| {
                        format!(
                            "{} {} {}",
                            text_name(&self.world, m.home),
                            m.scoreline(),
                            text_name(&self.world, m.away)
                        )
                    })
                    .unwrap_or_else(|| format!("{} partidos jugados", matches.len()));
                if career.finished {
                    format!("{summary} · temporada terminada · puesto {position}")
                } else {
                    format!("{summary} · puesto {position}")
                }
            }
            Err(error) => {
                self.career = Some(career);
                return self.error(error);
            }
        };
        self.career = Some(career);
        self.info(message)
    }

    /// Avanza la leyenda una fecha o el resto de la temporada, y la cierra si
    /// terminó (progresión, selección y ofertas de mercado).
    /// Avanza una fecha de la leyenda usando un resultado jugado en la ventana
    /// para el partido de su club.
    pub fn advance_legend_round_with(&mut self, played: Option<rb_comp::MatchResult>) -> Outcome {
        self.advance_legend_with(false, played)
    }

    fn advance_legend(&mut self, simulate_rest: bool) -> Outcome {
        self.advance_legend_with(simulate_rest, None)
    }

    fn advance_legend_with(
        &mut self,
        simulate_rest: bool,
        played: Option<rb_comp::MatchResult>,
    ) -> Outcome {
        let Some(mut legend) = self.legend.take() else {
            return self.error("no hay leyenda activa");
        };
        let seed = self.next_seed();
        let injected = played.and_then(|result| {
            legend
                .next_club_fixture()
                .map(|(competition, index, _)| (competition, index, result))
        });
        let played = if simulate_rest {
            legend
                .simulate_rest(&self.world, seed)
                .map(|count| format!("{count} partidos jugados por la leyenda"))
        } else {
            legend
                .play_next_round_with(&self.world, seed, injected)
                .map(|played| match played {
                    Some(played) => played.summary(&self.world),
                    None => "fecha jugada sin partido de tu club".into(),
                })
        };
        let mut message = match played {
            Ok(message) => message,
            Err(error) => {
                self.legend = Some(legend);
                return self.error(error);
            }
        };
        if legend.season_finished {
            match legend.finish_season(&self.world) {
                Ok(record) => message.push_str(&format!(
                    " · temporada cerrada: {} · overall {} · {} ofertas",
                    record.summary(),
                    record.overall_after,
                    record.offers
                )),
                Err(error) => {
                    self.legend = Some(legend);
                    return self.error(error);
                }
            }
        }
        let series = (
            legend.season.max(0) as u32,
            legend.stats.matches,
            legend.stats.goals,
            legend.trophies.len() as u32,
        );
        self.legend = Some(legend);
        self.record_series_result(series.0, series.1, series.2, series.3);
        self.info(message)
    }

    /// Pasa a la temporada siguiente aceptando una oferta (o quedándose).
    fn move_legend_club(&mut self, offer: Option<usize>) -> Outcome {
        let Some(mut legend) = self.legend.take() else {
            return self.error("no hay leyenda activa");
        };
        let result = legend.next_season(&self.world, offer);
        let retired = legend.retired;
        let season = legend.season;
        let age = legend.player.age;
        let club = legend.club_name(&self.world);
        self.legend = Some(legend);
        match result {
            Ok(accepted) => {
                let message = match accepted {
                    Some(offer) => format!("fichado por {club} · sueldo {}", offer.wage),
                    None => format!("seguís en {club}"),
                };
                self.navigate(Screen::LegendHub);
                if retired {
                    self.info(format!("{message} · retiro a los {age} años"))
                } else {
                    self.info(format!("{message} · temporada {season}"))
                }
            }
            Err(error) => self.error(error),
        }
    }

    fn info(&mut self, text: impl Into<String>) -> Outcome {
        self.message = Some(Message::info(text));
        Outcome::Redraw
    }

    fn error(&mut self, text: impl Into<String>) -> Outcome {
        self.message = Some(Message::err(text));
        Outcome::Redraw
    }

    // -- vista -------------------------------------------------------------

    pub fn view(&self) -> ScreenView {
        view::build(self)
    }
}

fn item(label: impl Into<String>, action: Action) -> MenuItem {
    MenuItem::new(label, action)
}

fn text_name(world: &World, team: TeamId) -> String {
    crate::text::team_name(world, team)
}

/// Etiqueta del formato de partido para los menús: `11v11` o `4v4 · cancha
/// 68x45` (el reducido muestra la cancha escalada).
pub fn format_label(format: rb_sim::MatchFormat) -> String {
    if format.is_small_sided() {
        let pitch = format.pitch();
        format!(
            "{} · cancha {:.0}x{:.0}",
            format.label(),
            pitch.length,
            pitch.width
        )
    } else {
        format.label()
    }
}

/// Etiqueta de una formación del draft a partir de sus líneas.
pub fn formation_label((goalkeepers, defenders, midfielders, forwards): (u8, u8, u8, u8)) -> String {
    format!("{defenders}-{midfielders}-{forwards} ({goalkeepers} arquero)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = rb_core::testing::tmp_root().join(format!(
            "rustball-screen-test-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn every_screen_builds_menu_and_view() {
        let mut state = AppState::sample();
        for screen in ALL_SCREENS {
            state.screen = screen;
            state.cursor = 0;
            assert!(!screen.title().is_empty());
            assert!(!screen.help().is_empty());
            let items = state.menu_items();
            assert!(!items.is_empty(), "{screen:?} sin ítems de menú");
            let view = state.view();
            assert_eq!(view.title, screen.title());
            assert_eq!(view.mode, screen.mode());
            assert!(!view.to_text().is_empty());
        }
    }

    #[test]
    fn navigation_history_and_home() {
        let mut state = AppState::sample();
        state.navigate(Screen::EditorMenu);
        state.navigate(Screen::TeamList);
        assert_eq!(state.screen, Screen::TeamList);
        assert_eq!(state.history, vec![Screen::MainMenu, Screen::EditorMenu]);
        state.back();
        assert_eq!(state.screen, Screen::EditorMenu);
        state.home();
        assert_eq!(state.screen, Screen::MainMenu);
        assert!(state.history.is_empty());
    }

    #[test]
    fn cursor_wraps_and_clamps() {
        let mut state = AppState::sample();
        let len = state.menu_items().len();
        assert!(len >= 2);
        state.cursor_up();
        assert_eq!(state.cursor, len - 1);
        state.cursor_down();
        assert_eq!(state.cursor, 0);
        state.set_cursor(len + 5);
        assert_eq!(state.cursor, 0);
        state.set_cursor(1);
        assert_eq!(state.cursor, 1);
    }

    #[test]
    fn friendly_flow_picks_teams_and_plays() {
        let mut state = AppState::sample();
        state.navigate(Screen::FriendlySetup);
        state.set_cursor(0);
        state.activate();
        assert_eq!(state.screen, Screen::TeamPicker);
        // Jerarquía estilo PES: país -> división -> equipo.
        for _ in 0..2 {
            let index = state
                .menu_items()
                .iter()
                .position(|item| {
                    matches!(
                        item.action,
                        Action::PickerCountry(_) | Action::PickerDivision(_)
                    )
                })
                .expect("hay países y divisiones");
            state.set_cursor(index);
            state.activate();
        }
        // La lista arranca después de los controles de búsqueda/orden.
        let first_team = state
            .menu_items()
            .iter()
            .position(|item| matches!(item.action, Action::PickTeam(_)))
            .expect("hay equipos en el selector");
        state.set_cursor(first_team);
        state.activate();
        assert_eq!(state.screen, Screen::FriendlySetup);
        assert!(state.friendly_home.is_some());

        let play = state
            .menu_items()
            .iter()
            .position(|i| i.label.contains("Jugar"))
            .unwrap();
        state.set_cursor(play);
        state.activate();
        assert_eq!(state.screen, Screen::MatchResult);
        assert!(state.last_match.is_some());
        assert!(state.view().lines[0].contains(" - "));
    }

    #[test]
    fn friendly_menu_cycles_match_mode_and_slot_devices() {
        let mut state = AppState::sample();
        state.navigate(Screen::FriendlySetup);
        let mode_index = state
            .menu_items()
            .iter()
            .position(|item| item.label.starts_with("Modo de partido"))
            .expect("el amistoso ofrece el modo de partido");
        let before = state.multiplayer.mode();
        state.set_cursor(mode_index);
        state.activate();
        assert_ne!(state.multiplayer.mode(), before);

        // La pantalla de controles lista una ranura por humano y rota su
        // dispositivo sin repetirlo entre ranuras.
        let controls_index = state
            .menu_items()
            .iter()
            .position(|item| item.label.starts_with("Controles"))
            .expect("el amistoso ofrece los controles");
        state.set_cursor(controls_index);
        state.activate();
        assert_eq!(state.screen, Screen::ControlsSetup);
        let device_before = state.multiplayer.device(0);
        let slot_index = state
            .menu_items()
            .iter()
            .position(|item| matches!(item.action, Action::Run(Command::CycleSlotDevice(0))))
            .expect("la ranura 0 es configurable");
        state.set_cursor(slot_index);
        state.activate();
        assert_ne!(state.multiplayer.device(0), device_before);
        let devices: Vec<_> = state
            .multiplayer
            .active_slots()
            .iter()
            .map(|(_, device)| *device)
            .collect();
        for (index, device) in devices.iter().enumerate() {
            assert!(!devices[index + 1..].contains(device));
        }
        // Volver regresa al amistoso.
        let back = state
            .menu_items()
            .iter()
            .position(|item| item.label == "Volver")
            .unwrap();
        state.set_cursor(back);
        state.activate();
        assert_eq!(state.screen, Screen::FriendlySetup);
    }

    #[test]
    fn controls_menu_opens_the_pad_button_mapping() {
        let mut state = AppState::sample();
        state.navigate(Screen::ControlsSetup);
        assert!(!state.pad_mapping_open);
        let index = state
            .menu_items()
            .iter()
            .position(|item| matches!(item.action, Action::Run(Command::OpenPadMapping)))
            .expect("la fila de botones del joystick está en el menú");
        state.set_cursor(index);
        state.activate();
        assert!(state.pad_mapping_open);
    }

    #[test]
    fn prompt_edits_team_name() {
        let mut state = AppState::sample();
        let team = *state.world.teams.keys().next().unwrap();
        state.selected_team = Some(team);
        state.navigate(Screen::TeamEditor);
        state.begin_prompt(PromptTarget::Team(team, TeamField::Name));
        assert!(state.pending_prompt.is_some());
        state.submit_prompt("Nuevo Nombre").unwrap();
        assert_eq!(state.world.team(team).unwrap().name, "Nuevo Nombre");
        assert!(state.pending_prompt.is_none());
    }

    #[test]
    fn invalid_prompt_keeps_pending_until_cancelled() {
        let mut state = AppState::sample();
        let team = *state.world.teams.keys().next().unwrap();
        state.begin_prompt(PromptTarget::Team(team, TeamField::Reputation));
        assert!(state.submit_prompt("999").is_err());
        assert!(state.pending_prompt.is_some());
        state.submit_prompt("").unwrap();
        assert!(state.pending_prompt.is_none());
    }

    #[test]
    fn custom_competition_flow_commits() {
        let mut state = AppState::sample();
        state.run_command(Command::NewCustomCompetition);
        assert_eq!(state.screen, Screen::CustomCompetitionEditor);
        state
            .custom
            .set_field(CustomField::GroupCount, "2")
            .unwrap();
        state
            .custom
            .set_field(CustomField::QualifyPerGroup, "2")
            .unwrap();
        state.run_command(Command::AddAllTeamsToCustom);
        assert_eq!(state.custom.spec.teams.len(), state.world.teams.len());
        let before = state.world.competitions.len();
        state.run_command(Command::CommitCustomCompetition);
        assert_eq!(state.world.competitions.len(), before + 1);
        assert_eq!(state.screen, Screen::CompetitionDetail);
        let competition = state
            .world
            .competition(state.selected_competition.unwrap())
            .unwrap();
        assert!(competition.has_groups());
    }

    #[test]
    fn save_and_load_roundtrip_through_state() {
        let dir = temp_dir("state-save");
        let mut state = AppState::sample();
        state.set_save_dir(dir.clone());
        state.begin_prompt(PromptTarget::Save);
        state.submit_prompt("mi partida").unwrap();
        assert_eq!(state.saves.len(), 1);

        let team = *state.world.teams.keys().next().unwrap();
        state.world.remove_team(team);
        assert!(state.world.team(team).is_none());

        state.run_command(Command::LoadSave("mi partida".into()));
        assert!(state.world.team(team).is_some());
        assert_eq!(state.screen, Screen::MainMenu);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_json_is_not_offered_as_a_saved_game() {
        let dir = temp_dir("profile-not-game");
        std::fs::create_dir_all(&dir).unwrap();
        let profile = r#"{"version":1,"stats":{"matches_played":3}}"#;
        std::fs::write(dir.join("profile.json"), profile).unwrap();

        let mut state = AppState::sample();
        state.set_save_dir(dir.clone());
        state.refresh_saves();
        assert!(
            state.saves.is_empty(),
            "profile.json no es una partida: {:?}",
            state.saves
        );

        let lines = crate::main_menu::status_lines(
            &state,
            crate::main_menu::ScreenInfo::new(false, 1600, 900),
        );
        let saved = lines
            .iter()
            .find(|line| line.label == "GUARDADO")
            .expect("el menú principal muestra la línea GUARDADO");
        assert_eq!(saved.value, "Sin partidas guardadas");
        assert!(!saved.value.contains("1 partida guardada"));

        state.navigate(Screen::SaveLoad);
        let labels: Vec<String> = state
            .menu_items()
            .into_iter()
            .map(|item| item.label)
            .collect();
        assert!(
            !labels.iter().any(|label| label.contains("profile")),
            "no debe ofrecer Cargar/Borrar profile: {labels:?}"
        );
        assert!(
            !labels
                .iter()
                .any(|label| label.starts_with("Cargar ") || label.starts_with("Borrar ")),
            "{labels:?}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("profile.json")).unwrap(),
            profile
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reserved_names_are_rejected_through_state_without_touching_files() {
        let dir = temp_dir("reserved-state");
        std::fs::create_dir_all(&dir).unwrap();
        let profile = r#"{"version":1,"stats":{"matches_played":7}}"#;
        std::fs::write(dir.join("profile.json"), profile).unwrap();

        let mut state = AppState::sample();
        state.set_save_dir(dir.clone());

        state.begin_prompt(PromptTarget::Save);
        let error = state.submit_prompt("profile").unwrap_err();
        assert!(error.contains("'profile'"), "{error}");
        assert!(error.contains("reservado"), "{error}");
        assert!(state.saves.is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.join("profile.json")).unwrap(),
            profile
        );
        state.cancel_prompt();

        state.run_command(Command::LoadSave("profile".into()));
        let message = state.message.as_ref().expect("mensaje de error al cargar");
        assert!(message.error, "{message:?}");
        assert!(message.text.contains("reservado"), "{message:?}");
        assert_eq!(
            std::fs::read_to_string(dir.join("profile.json")).unwrap(),
            profile
        );

        state.run_command(Command::DeleteSave("profile".into()));
        let message = state.message.as_ref().expect("mensaje de error al borrar");
        assert!(message.error, "{message:?}");
        assert!(message.text.contains("reservado"), "{message:?}");
        assert_eq!(
            std::fs::read_to_string(dir.join("profile.json")).unwrap(),
            profile
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn career_flow_advances_and_renews() {
        let mut state = AppState::sample();
        state.run_command(Command::StartCareer);
        assert_eq!(state.screen, Screen::CareerHub);
        assert!(state.career.is_some());

        state.run_command(Command::AdvanceCareerRound);
        assert_eq!(state.career.as_ref().unwrap().round, 1);

        state.run_command(Command::SimulateCareerSeason);
        assert!(state.career.as_ref().unwrap().finished);

        state.run_command(Command::NewCareerSeason);
        assert!(!state.career.as_ref().unwrap().finished);
        assert_eq!(state.career.as_ref().unwrap().round, 0);
    }

    #[test]
    fn career_market_signs_player() {
        let mut state = AppState::sample();
        state.run_command(Command::StartCareer);
        let career_team = state.career.as_ref().unwrap().team;
        state.world.team_mut(career_team).unwrap().budget = 1_000_000;
        let candidate = state
            .career
            .as_ref()
            .unwrap()
            .market_candidates(&state.world)[0];
        state.run_command(Command::SignCareerTarget(candidate));
        assert_eq!(
            state.world.player(candidate).unwrap().team,
            Some(career_team)
        );
    }

    #[test]
    fn career_squad_sells_player() {
        let mut state = AppState::sample();
        state.run_command(Command::StartCareer);
        let career_team = state.career.as_ref().unwrap().team;
        let other = *state
            .world
            .teams
            .keys()
            .find(|id| **id != career_team)
            .unwrap();
        state.world.team_mut(other).unwrap().budget = 1_000_000;
        let player = state.world.team(career_team).unwrap().squad[0];
        let budget = state.world.team(career_team).unwrap().budget;

        state.navigate(Screen::CareerSquad);
        state.run_command(Command::SellCareerPlayer(player));

        assert!(!state
            .world
            .team(career_team)
            .unwrap()
            .squad
            .contains(&player));
        assert!(state.world.team(career_team).unwrap().budget > budget);
        assert!(!state.message.as_ref().unwrap().error);
        assert!(state.world.validate().is_empty());
    }

    #[test]
    fn career_save_and_load_through_state() {
        let dir = temp_dir("career-save");
        let mut state = AppState::sample();
        state.set_save_dir(dir.clone());
        state.run_command(Command::StartCareer);
        state.run_command(Command::AdvanceCareerRound);
        let round = state.career.as_ref().unwrap().round;
        state.begin_prompt(PromptTarget::CareerSave);
        state.submit_prompt("mi carrera").unwrap();
        assert_eq!(state.career_saves.len(), 1);

        state.career = None;
        state.run_command(Command::LoadCareer("mi carrera".into()));
        let career = state.career.as_ref().expect("carrera cargada");
        assert_eq!(career.round, round);
        assert_eq!(state.screen, Screen::CareerHub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legend_flow_advances_and_renews() {
        let mut state = AppState::sample();
        state.navigate(Screen::LegendSetup);
        state.run_command(Command::StartLegend);
        assert_eq!(state.screen, Screen::LegendHub);
        assert!(state.legend.is_some());

        state.run_command(Command::AdvanceLegendRound);
        assert_eq!(state.legend.as_ref().unwrap().round, 1);

        state.run_command(Command::SimulateLegendSeason);
        assert!(state.legend.as_ref().unwrap().season_finished);
        assert_eq!(state.legend.as_ref().unwrap().history.len(), 1);

        state.run_command(Command::NewLegendSeason);
        assert!(!state.legend.as_ref().unwrap().season_finished);
        assert_eq!(state.legend.as_ref().unwrap().round, 0);
    }

    #[test]
    fn legend_round_uses_the_injected_match_result() {
        let mut state = AppState::sample();
        state.navigate(Screen::LegendSetup);
        state.run_command(Command::StartLegend);
        let scheduled = state
            .legend
            .as_ref()
            .unwrap()
            .next_club_fixture()
            .map(|(_, _, scheduled)| scheduled)
            .expect("la primera fecha tiene partido del club");
        let _ = state.advance_legend_round_with(Some(rb_comp::MatchResult::new(9, 0)));
        let last = state
            .legend
            .as_ref()
            .unwrap()
            .last_match()
            .copied()
            .expect("se jugó el partido de la leyenda");
        assert_eq!(last.home, scheduled.home);
        assert_eq!(last.away, scheduled.away);
        assert_eq!((last.home_goals, last.away_goals), (9, 0));
    }

    #[test]
    fn legend_market_accepts_offer_through_state() {
        let mut state = AppState::sample();
        state.run_command(Command::StartLegend);
        state.run_command(Command::SimulateLegendSeason);
        let old_club = state.legend.as_ref().unwrap().club;
        assert!(!state.legend.as_ref().unwrap().offers.is_empty());
        state.run_command(Command::AcceptLegendOffer(0));
        assert_ne!(state.legend.as_ref().unwrap().club, old_club);
        assert_eq!(state.screen, Screen::LegendHub);
    }

    #[test]
    fn legend_prompt_edits_setup() {
        let mut state = AppState::sample();
        state.begin_prompt(PromptTarget::Legend(LegendField::Name));
        assert!(state.pending_prompt.is_some());
        state.submit_prompt("Nombre de Prueba").unwrap();
        assert_eq!(state.legend_setup.name, "Nombre de Prueba");
        assert!(state.pending_prompt.is_none());
    }

    #[test]
    fn training_requires_player_then_scores() {
        let mut state = AppState::sample();
        state.run_command(Command::RunTraining(TrainingDrill::Shooting));
        assert!(state.message.as_ref().unwrap().error);
        assert_eq!(state.screen, Screen::MainMenu);

        let player = *state.world.players.keys().next().unwrap();
        state.training.player = Some(player);
        state.run_command(Command::RunTraining(TrainingDrill::Shooting));
        assert_eq!(state.screen, Screen::TrainingSession);
        state.run_command(Command::TrainingAttempt);
        assert_eq!(state.training.attempts, 1);
        assert!(state.training.score > 0);
        state.run_command(Command::ResetTraining);
        assert_eq!(state.training.attempts, 0);
    }

    /// Estado con una carrera activa y un jugador del plantel elegido.
    fn career_state() -> (AppState, PlayerId) {
        let mut state = AppState::sample();
        let team = *state.world.teams.keys().next().unwrap();
        let career = Career::new(&state.world, team, 11).unwrap();
        let player = career.squad_players(&state.world)[0];
        state.career = Some(career);
        (state, player)
    }

    #[test]
    fn career_individual_training_flow_assigns_cycles_and_cancels() {
        let (mut state, player) = career_state();
        state.navigate(Screen::CareerTraining);
        // Asignar desde el selector de jugadores del plantel.
        state.open_picker(PickTarget::CareerTrainingPlayer);
        assert_eq!(state.screen, Screen::PlayerPicker);
        state.pick_player(player);
        assert_eq!(state.screen, Screen::CareerTraining);
        let plan = state
            .career
            .as_ref()
            .unwrap()
            .individual_training
            .plan(player)
            .unwrap();
        assert_eq!(plan.focus, IndividualFocus::Finishing);
        assert_eq!(plan.intensity, TrainingIntensity::Normal);
        // La vista muestra estado y progreso esperado.
        let view = state.view();
        assert!(view.lines.iter().any(|line| line.contains("en curso")));
        assert!(view.lines.iter().any(|line| line.contains("esperado")));
        // Rotar foco, habilidad e intensidad desde el menú.
        state.run_command(Command::CycleIndividualFocus(player));
        state.run_command(Command::CycleIndividualAbility(player));
        state.run_command(Command::CycleIndividualIntensity(player));
        let plan = state
            .career
            .as_ref()
            .unwrap()
            .individual_training
            .plan(player)
            .unwrap();
        assert_eq!(plan.focus, IndividualFocus::Passing);
        assert_eq!(plan.intensity, TrainingIntensity::Hard);
        assert!(plan.focus.attributes().contains(&plan.ability));
        // Cancelar libera el cupo y desarma el plan.
        state.run_command(Command::CancelIndividualTraining(player));
        assert!(state
            .career
            .as_ref()
            .unwrap()
            .individual_training
            .plan(player)
            .is_none());
    }

    #[test]
    fn career_training_picker_lists_only_the_squad() {
        let (mut state, _) = career_state();
        let squad = state
            .career
            .as_ref()
            .unwrap()
            .squad_players(&state.world);
        state.navigate(Screen::CareerTraining);
        state.open_picker(PickTarget::CareerTrainingPlayer);
        let picks: Vec<PlayerId> = state
            .menu_items()
            .iter()
            .filter_map(|item| match item.action {
                Action::PickPlayer(id) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(picks.len(), squad.len());
        assert!(picks.iter().all(|id| squad.contains(id)));
    }

    #[test]
    fn editor_creates_and_deletes_team() {
        let mut state = AppState::sample();
        state.navigate(Screen::TeamList);
        state.begin_prompt(PromptTarget::NewTeam);
        state.submit_prompt("Equipo Test").unwrap();
        assert_eq!(state.screen, Screen::TeamEditor);
        let team = state.selected_team.unwrap();
        assert_eq!(state.world.team(team).unwrap().name, "Equipo Test");
        state.run_command(Command::DeleteTeam(team));
        assert!(state.world.team(team).is_none());
    }

    #[test]
    fn competition_creation_and_rules_edit() {
        let mut state = AppState::sample();
        state.run_command(Command::NewLeague);
        assert_eq!(state.screen, Screen::CompetitionDetail);
        let competition = state.selected_competition.unwrap();
        state.begin_prompt(PromptTarget::CompetitionRule(
            competition,
            CompetitionRuleField::Substitutions,
        ));
        state.submit_prompt("5").unwrap();
        assert_eq!(
            state
                .world
                .competition(competition)
                .unwrap()
                .rules
                .substitutions,
            5
        );
        state.run_command(Command::DeleteCompetition(competition));
        assert!(state.world.competition(competition).is_none());
    }

    #[test]
    fn picker_filters_and_toggles() {
        let mut state = AppState::sample();
        state.navigate(Screen::CustomCompetitionEditor);
        state.open_picker(PickTarget::CustomTeam);
        let team = *state.world.teams.keys().next().unwrap();
        state.pick_team(team);
        assert!(state.custom.has_team(team));
        assert_eq!(state.screen, Screen::TeamPicker);
        state.pick_team(team);
        assert!(!state.custom.has_team(team));
    }

    /// Nombres de equipo que muestra el selector, en orden.
    fn picker_team_names(state: &AppState) -> Vec<String> {
        state
            .menu_items()
            .iter()
            .filter_map(|item| match &item.action {
                Action::PickTeam(_) => Some(item.label.clone()),
                _ => None,
            })
            .collect()
    }

    /// Nombres en el orden plano del selector, sin encabezados de grupo.
    fn picker_sorted_names(state: &AppState) -> Vec<String> {
        state
            .sorted_team_ids()
            .iter()
            .filter_map(|id| state.world.team(*id))
            .map(|team| team.name.clone())
            .collect()
    }

    #[test]
    fn team_picker_filters_by_case_and_accent() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        // Sin filtro manda la jerarquía; el universo plano sigue completo.
        assert_eq!(state.sorted_team_ids().len(), state.world.teams.len());

        // Minúsculas y sin acento encuentran «Atlético del Sur» y «Atlético Pampa».
        state.picker_set_query("atletico");
        let names = picker_team_names(&state);
        // El mundo de ejemplo crece con las ligas: no fijamos la cantidad exacta.
        assert!(names.len() >= 2);
        assert!(names.iter().any(|name| name.contains("Atlético del Sur")));
        assert!(names.iter().any(|name| name.contains("Atlético Pampa")));

        // Mayúsculas y acento también.
        state.picker_set_query("ATLÉTICO");
        assert_eq!(state.picker_result_count(), names.len());

        // El filtro también mira ciudad y país.
        state.picker_set_query("cordoba");
        let cordoba = picker_team_names(&state);
        assert!(cordoba.iter().any(|name| name == "Ferrocarril Central"));
        assert!(!cordoba.is_empty());
    }

    #[test]
    fn team_picker_empty_result_keeps_controls_and_back() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        state.picker_set_query("zzzz");

        assert_eq!(state.picker_result_count(), 0);
        let items = state.menu_items();
        assert!(items
            .iter()
            .all(|item| !matches!(item.action, Action::PickTeam(_))));
        assert_eq!(items.last().unwrap().action, Action::Back);

        let view = state.view();
        assert!(view
            .lines
            .iter()
            .any(|line| line.contains("Sin resultados")));
        assert!(view.menu.iter().any(|line| line.contains("Buscar equipo")));
    }

    #[test]
    fn team_picker_enter_returns_filtered_team() {
        let mut state = AppState::sample();
        state.navigate(Screen::FriendlySetup);
        state.open_picker(PickTarget::FriendlyHome);
        let target = state
            .world
            .teams
            .values()
            .find(|team| team.name.contains("Ribera"))
            .unwrap()
            .id;

        state.picker_set_query("ribera");
        // El cursor se posiciona en el primer resultado del filtro.
        assert_eq!(
            state.menu_items()[state.cursor].action,
            Action::PickTeam(target)
        );
        state.activate();
        assert_eq!(state.screen, Screen::FriendlySetup);
        assert_eq!(state.friendly_home, Some(target));
    }

    #[test]
    fn picker_navigates_filtered_list() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        state.picker_set_query("atletico");
        let ids: Vec<TeamId> = state
            .menu_items()
            .iter()
            .filter_map(|item| match item.action {
                Action::PickTeam(id) => Some(id),
                _ => None,
            })
            .collect();
        assert!(ids.len() >= 2);
        assert_eq!(
            state.menu_items()[state.cursor].action,
            Action::PickTeam(ids[0])
        );
        state.cursor_down();
        assert_eq!(
            state.menu_items()[state.cursor].action,
            Action::PickTeam(ids[1])
        );
    }

    #[test]
    fn picker_search_prompt_applies_and_empty_clears() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        let total = state.world.teams.len();

        state.begin_prompt(PromptTarget::PickerSearch);
        let prompt = state.pending_prompt.clone().expect("prompt de búsqueda");
        assert_eq!(prompt.label, "Buscar en la lista");
        assert_eq!(prompt.current, "");
        state.submit_prompt("sur").unwrap();
        assert_eq!(state.picker_query(), "sur");
        assert!(state.pending_prompt.is_none());
        assert!(state.picker_result_count() >= 1);

        // Vacío en la búsqueda no cancela: limpia el filtro (a diferencia del
        // resto de los prompts) y vuelve al primer nivel de la jerarquía.
        state.begin_prompt(PromptTarget::PickerSearch);
        let message = state.submit_prompt("").unwrap();
        assert!(message.contains("filtro borrado"));
        assert_eq!(state.picker_query(), "");
        assert_eq!(state.picker_path.stage, PickerStage::Country);
        assert_eq!(
            state
                .menu_items()
                .iter()
                .filter(|item| matches!(item.action, Action::PickerCountry(_)))
                .count(),
            crate::picker::country_entries(&state.world, &state.sorted_team_ids()).len()
        );
        assert_eq!(state.sorted_team_ids().len(), total);
    }

    #[test]
    fn picker_clear_command_restores_full_list() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        let total = state.sorted_team_ids().len();
        state.picker_set_query("sur");
        assert!(state.picker_result_count() < total);
        state.run_command(Command::ClearPickerFilter);
        assert_eq!(state.picker_query(), "");
        assert_eq!(state.picker_path.stage, PickerStage::Country);
        assert_eq!(state.sorted_team_ids().len(), total);
        assert_eq!(state.cursor, 0);
    }

    #[test]
    fn picker_incremental_typing_filters_and_backspace_restores() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        let full = state.sorted_team_ids().len();
        for c in "ribera".chars() {
            assert!(state.picker_push_char(c));
        }
        assert_eq!(state.picker_query(), "ribera");
        assert_eq!(state.picker_result_count(), 1);
        while state.picker_pop_char() {}
        assert_eq!(state.picker_query(), "");
        assert_eq!(state.picker_path.stage, PickerStage::Country);
        assert_eq!(state.sorted_team_ids().len(), full);
    }

    #[test]
    fn player_picker_filters_and_returns_player() {
        let mut state = AppState::sample();
        state.navigate(Screen::TrainingMenu);
        state.open_picker(PickTarget::TrainingPlayer);
        assert_eq!(state.screen, Screen::PlayerPicker);

        let name = state.world.players.values().next().unwrap().name.clone();
        state.picker_set_query(&name.to_uppercase());
        let picked = match state.menu_items()[state.cursor].action {
            Action::PickPlayer(id) => id,
            _ => panic!("el cursor debe quedar sobre un jugador filtrado"),
        };
        state.activate();
        assert_eq!(state.screen, Screen::TrainingMenu);
        assert_eq!(state.training.player, Some(picked));
    }

    #[test]
    fn picker_sorts_by_league_and_country() {
        use rb_data::{Competition, World};

        let mut world = World::empty();
        let zeta = world.create_team("Zeta United");
        let alfa = world.create_team("Alfa FC");
        let beta = world.create_team("Beta Sporting");
        world.team_mut(zeta).unwrap().country = "Argentina".into();
        world.team_mut(alfa).unwrap().country = "Brasil".into();
        world.team_mut(beta).unwrap().country = "Argentina".into();

        // Liga B: Zeta y Alfa. Liga A: Beta.
        let mut league_b = Competition::empty(world.alloc_competition_id());
        league_b.name = "Liga B".into();
        league_b.kind = CompetitionKind::League;
        league_b.teams = vec![zeta, alfa];
        world.add_competition(league_b);
        let mut league_a = Competition::empty(world.alloc_competition_id());
        league_a.name = "Liga A".into();
        league_a.kind = CompetitionKind::League;
        league_a.teams = vec![beta];
        world.add_competition(league_a);

        let mut state = AppState::new(world);
        state.open_picker(PickTarget::FriendlyHome);

        // Orden por defecto: nombre.
        assert_eq!(
            picker_sorted_names(&state),
            vec!["Alfa FC", "Beta Sporting", "Zeta United"]
        );

        // Liga: primero Liga A (Beta), después Liga B (Alfa, Zeta por nombre).
        state.picker_cycle_sort();
        assert_eq!(state.picker.sort(), PickerSort::League);
        assert_eq!(
            picker_sorted_names(&state),
            vec!["Beta Sporting", "Alfa FC", "Zeta United"]
        );

        // País: Argentina (Beta, Zeta) antes que Brasil (Alfa).
        state.picker_cycle_sort();
        assert_eq!(
            picker_sorted_names(&state),
            vec!["Beta Sporting", "Zeta United", "Alfa FC"]
        );
    }

    #[test]
    fn team_picker_search_keeps_flat_grouped_list() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        // Con búsqueda activa se salta la jerarquía y se ve la lista plana
        // agrupada por país y división (con las selecciones aparte).
        state.picker_set_query("a");

        let items = state.menu_items();
        let headings: Vec<&str> = items
            .iter()
            .filter(|item| item.action == Action::Heading)
            .map(|item| item.label.as_str())
            .collect();
        assert!(
            !headings.is_empty(),
            "hay un encabezado por país y división"
        );

        // Cada encabezado va seguido por al menos un equipo.
        for (index, item) in items.iter().enumerate() {
            if item.action == Action::Heading {
                assert!(
                    matches!(
                        items.get(index + 1).map(|next| &next.action),
                        Some(Action::PickTeam(_))
                    ),
                    "encabezado sin equipos: {}",
                    item.label
                );
            }
        }

        // Los equipos de un mismo grupo quedan juntos: la lista de PickTeam de
        // cada grupo coincide con la de `team_groups`.
        let ids = state.sorted_team_ids();
        let groups = crate::team_groups(&state.world, &ids);
        let mut cursor = items
            .iter()
            .position(|item| item.action == Action::Heading)
            .expect("primer encabezado");
        for group in groups {
            assert_eq!(items[cursor].label, group.heading());
            assert_eq!(items[cursor].action, Action::Heading);
            for team in group.teams {
                cursor += 1;
                assert_eq!(items[cursor].action, Action::PickTeam(team));
            }
            cursor += 1;
        }
        assert_eq!(items[cursor].action, Action::Back);
    }

    #[test]
    fn team_picker_hierarchy_navigates_deep_and_back() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        let ids = state.sorted_team_ids();
        let countries = crate::picker::country_entries(&state.world, &ids);
        assert!(countries.len() >= 8, "un país por grupo");
        let country_actions: Vec<Action> = state
            .menu_items()
            .iter()
            .filter(|item| matches!(item.action, Action::PickerCountry(_)))
            .map(|item| item.action.clone())
            .collect();
        assert_eq!(country_actions.len(), countries.len());
        assert_eq!(
            country_actions.last(),
            Some(&Action::PickerCountry(PickerScope::National)),
            "las selecciones son una categoría propia al final"
        );

        // Nivel 1 -> 2: entrar al primer país muestra sus divisiones.
        let first = countries[0].scope.clone();
        let index = state
            .menu_items()
            .iter()
            .position(|item| item.action == Action::PickerCountry(first.clone()))
            .unwrap();
        state.set_cursor(index);
        state.activate();
        assert_eq!(state.picker_path.stage, PickerStage::Division);
        assert_eq!(state.picker_path.scope, Some(first.clone()));
        let divisions = crate::picker::division_entries(&state.world, &ids, &first);
        assert!(!divisions.is_empty());
        assert_eq!(
            state
                .menu_items()
                .iter()
                .filter(|item| matches!(item.action, Action::PickerDivision(_)))
                .count(),
            divisions.len()
        );

        // Nivel 2 -> 3: entrar a la primera división lista solo esos equipos.
        let index = state
            .menu_items()
            .iter()
            .position(|item| matches!(item.action, Action::PickerDivision(_)))
            .unwrap();
        state.set_cursor(index);
        state.activate();
        assert_eq!(state.picker_path.stage, PickerStage::Team);
        let expected =
            crate::picker::scope_teams(&state.world, &ids, &first, &divisions[0].name);
        let teams: Vec<TeamId> = state
            .menu_items()
            .iter()
            .filter_map(|item| match item.action {
                Action::PickTeam(team) => Some(team),
                _ => None,
            })
            .collect();
        assert_eq!(teams, expected);
        assert!(!teams.is_empty());

        // Volver sube un nivel por vez; desde el primer nivel sale de la pantalla.
        state.back();
        assert_eq!(state.picker_path.stage, PickerStage::Division);
        state.back();
        assert_eq!(state.picker_path.stage, PickerStage::Country);
        state.back();
        assert_eq!(state.screen, Screen::MainMenu);
    }

    #[test]
    fn picker_result_count_matches_scope_at_every_level() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        // Nivel país: cuenta los equipos de todos los países, no las filas de país.
        assert_eq!(state.picker_result_count(), state.world.teams.len());
        assert_eq!(state.picker_result_count(), state.picker_scope_count());
        let ids = state.sorted_team_ids();
        let countries = crate::picker::country_entries(&state.world, &ids);
        let first = countries[0].scope.clone();
        let team_count = countries[0].teams;
        // Entrar al primer país: cuenta los equipos de ese país.
        let index = state
            .menu_items()
            .iter()
            .position(|item| item.action == Action::PickerCountry(first.clone()))
            .unwrap();
        state.set_cursor(index);
        state.activate();
        assert_eq!(state.picker_result_count(), state.picker_scope_count());
        assert_eq!(state.picker_result_count(), team_count);
        assert!(state.picker_result_count() > 0, "un país tiene equipos");
        // Una búsqueda activa filtra los equipos contados.
        state.picker_set_query("zzzz");
        assert_eq!(state.picker_result_count(), 0);
        assert!(state
            .view()
            .lines
            .iter()
            .any(|line| line.contains("Sin resultados")));

        // En el selector de jugadores cuenta los jugadores que pasan el filtro.
        let mut state = AppState::sample();
        state.open_picker(PickTarget::TrainingPlayer);
        assert_eq!(state.screen, Screen::PlayerPicker);
        assert!(state.picker_result_count() > 0);
        let first_player = state
            .menu_items()
            .iter()
            .find_map(|item| match item.action {
                Action::PickPlayer(id) => Some(id),
                _ => None,
            })
            .expect("hay jugadores para entrenar");
        let name = state.world.player(first_player).unwrap().name.clone();
        state.picker_set_query(&name);
        assert!(state.picker_result_count() >= 1);
        assert!(state.picker_result_count() < state.world.players.len());
    }

    #[test]
    fn cursor_skips_group_headings() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        // La lista plana con encabezados aparece al buscar.
        state.picker_set_query("a");
        let items = state.menu_items();

        // set_cursor sobre un encabezado cae en el equipo siguiente.
        let heading = items
            .iter()
            .position(|item| item.action == Action::Heading)
            .expect("hay encabezados");
        state.set_cursor(heading);
        assert_ne!(state.menu_items()[state.cursor].action, Action::Heading);

        // cursor_down/up nunca se detienen en un encabezado.
        for _ in 0..items.len() * 2 {
            state.cursor_down();
            assert_ne!(state.menu_items()[state.cursor].action, Action::Heading);
            state.cursor_up();
            assert_ne!(state.menu_items()[state.cursor].action, Action::Heading);
        }

        // Activar un encabezado no hace nada (no navega ni rompe).
        state.cursor = heading;
        let screen = state.screen;
        assert_eq!(state.activate(), Outcome::Redraw);
        assert_eq!(state.screen, screen);
    }

    #[test]
    fn friendly_setup_edits_formations_before_playing() {
        let mut state = AppState::sample();
        state.navigate(Screen::FriendlySetup);
        let home = state.friendly_home.expect("local elegido");
        let away = state.friendly_away.expect("visitante elegido");

        // La formación se edita desde el editor del equipo (en la ventana, el
        // once inicial la incluye); acá se prueba el prompt de formación.
        for (team, formation) in [(home, "4-4-2"), (away, "3-5-2")] {
            state.begin_prompt(PromptTarget::Team(team, TeamField::Formation));
            state.submit_prompt(formation).unwrap();
            assert_eq!(
                state.world.team(team).unwrap().tactics.formation.name,
                formation
            );
        }

        // El motor del partido arma los equipos con la formación editada.
        let config = rb_sim::MatchConfig::friendly(&state.world, home, away, 7);
        let engine = rb_sim::MatchEngine::new(&state.world, config);
        assert_eq!(engine.teams[0].formation.name, "4-4-2");
        assert_eq!(engine.teams[1].formation.name, "3-5-2");
    }

    #[test]
    fn friendly_setup_manages_lineup_before_playing() {
        let mut state = AppState::sample();
        state.navigate(Screen::FriendlySetup);
        let home = state.friendly_home.expect("local elegido");

        let index = state
            .menu_items()
            .iter()
            .position(|item| item.label.starts_with("Once inicial local"))
            .expect("ítem del once inicial");
        state.set_cursor(index);
        state.activate();
        let prompt = state.pending_prompt.clone().expect("prompt de alineación");
        assert_eq!(prompt.target, PromptTarget::Lineup(home));
        state.submit_prompt("auto").unwrap();
        let lineup = state.lineup(home);
        assert!(lineup.is_complete());
        assert_eq!(lineup.starters.len(), crate::lineup::STARTERS);
        assert!(state.lineups.get(home).is_some());

        // Cambiar capitán por dorsal.
        let captain = lineup.captain.expect("capitán");
        let other = lineup
            .starters
            .iter()
            .copied()
            .find(|id| *id != captain)
            .unwrap();
        let other_number = state.world.player(other).unwrap().number;
        state.begin_prompt(PromptTarget::Lineup(home));
        state
            .submit_prompt(&format!("cap {other_number}"))
            .unwrap();
        assert_eq!(state.lineup(home).captain, Some(other));

        // Dorsal inválido: el prompt queda pendiente para reintentar.
        state.begin_prompt(PromptTarget::Lineup(home));
        assert!(state.submit_prompt("9999").is_err());
        assert!(state.pending_prompt.is_some());
        state.cancel_prompt();
    }

    #[test]
    fn picker_view_shows_count_filter_and_shortcuts() {
        let mut state = AppState::sample();
        state.open_picker(PickTarget::FriendlyHome);
        state.picker_set_query("sur");

        let view = state.view();
        let lines = view.lines.join("\n");
        assert!(lines.contains("resultado"));
        assert!(lines.contains("filtro «sur»"));
        assert!(lines.contains("Atajos:"));
        assert!(view.footer.contains("Buscar"));

        state.begin_prompt(PromptTarget::PickerSearch);
        let view = state.view();
        let prompt = view.prompt.expect("prompt de búsqueda visible");
        assert_eq!(prompt.current, "sur");
        assert_eq!(prompt.hint, "texto a buscar · vacío limpia el filtro");
        assert_eq!(
            view.footer,
            "escribí el texto y enter · vacío = limpiar filtro"
        );
    }

    #[test]
    fn settings_toggle_the_dynamic_coach_per_mode() {
        let mut state = AppState::sample();
        state.navigate(Screen::Settings);
        let labels: Vec<String> = state
            .menu_items()
            .into_iter()
            .map(|item| item.label)
            .collect();
        assert!(
            labels.iter().any(|label| label.contains("Entrenador rival (amistoso)")),
            "{labels:?}"
        );
        let before = state.coach;
        state.run_command(Command::ToggleCoach(CoachMode::Friendly));
        assert_eq!(state.coach.friendly, !before.friendly);
        assert_eq!(state.coach.competition, before.competition);
        // El ítem del menú refleja el valor nuevo.
        let labels: Vec<String> = state
            .menu_items()
            .into_iter()
            .map(|item| item.label)
            .collect();
        let expected = if state.coach.friendly { "sí" } else { "no" };
        assert!(labels
            .iter()
            .any(|label| label == &format!("Entrenador rival (amistoso): {expected}")));
    }

    #[test]
    fn profile_screen_shows_medals_records_and_stats() {
        let mut state = AppState::sample();
        state.record_friendly_result(2, 0);
        state.record_training_result("Remate", 40, true);
        state.record_scenario_result("Liga de prueba", 12, true);
        state.record_ladder_result(2, 1, 1, false);
        state.record_series_result(1, 8, 5, 0);
        state.navigate(Screen::Profile);
        let view = state.view();
        let text = view.lines.join("\n");
        assert!(text.contains("MEDALLAS POR ACTIVIDAD"), "{text}");
        assert!(text.contains("Entrenamiento"), "{text}");
        assert!(text.contains("RÉCORDS DE ENTRENAMIENTO"), "{text}");
        assert!(text.contains("Remate"), "{text}");
        assert!(text.contains("ESCALERA DE CARRERA"), "{text}");
        assert!(text.contains("SERIE DE LEYENDA"), "{text}");
        assert!(text.contains('%'), "las barras muestran porcentaje: {text}");
        assert!(state
            .menu_items()
            .iter()
            .any(|item| matches!(item.action, Action::Prompt(PromptTarget::ProfileReset))));
    }

    #[test]
    fn profile_reset_requires_confirmation() {
        let mut state = AppState::sample();
        state.record_friendly_result(3, 1);
        assert_eq!(state.profile.stats.matches_played, 1);
        state.begin_prompt(PromptTarget::ProfileReset);
        assert!(state.submit_prompt("no").is_err());
        assert_eq!(state.profile.stats.matches_played, 1, "no borra sin confirmar");
        state.submit_prompt("borrar").unwrap();
        assert_eq!(state.profile, LocalProfile::new());
        assert!(state.profile_dirty);
    }

    #[test]
    fn profile_persists_between_app_states() {
        let dir = temp_dir("profile");
        let mut first = AppState::sample();
        first.set_save_dir(dir.clone());
        first.load_profile();
        first.record_friendly_result(4, 2);
        first.record_training_result("Pases", 33, true);
        first.flush_profile();
        assert!(!first.profile_dirty);

        let mut second = AppState::sample();
        second.set_save_dir(dir.clone());
        second.load_profile();
        assert_eq!(second.profile, first.profile);
        assert_eq!(second.profile.stats.matches_played, 1);
        assert_eq!(second.profile.stats.matches_won, 1);
        assert_eq!(second.profile.drill_record("Pases").unwrap().best, 33);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn callup_picker_lists_only_eligible_uncalled_players() {
        use rb_data::international::{national_teams, player_eligible};

        let mut state = AppState::sample();
        let selection = national_teams(&state.world)[0].team;
        state.open_picker(PickTarget::CallUpNational(selection));
        assert_eq!(state.screen, Screen::PlayerPicker);

        let visible: Vec<PlayerId> = state.sorted_players().iter().map(|p| p.id).collect();
        assert!(!visible.is_empty());
        assert!(visible
            .iter()
            .all(|id| player_eligible(&state.world, selection, *id)));
        assert!(visible.iter().all(|id| !state
            .world
            .national_squad(selection)
            .map(|squad| squad.contains(*id))
            .unwrap_or(false)));

        let chosen = visible[0];
        let club_before = state.world.player(chosen).unwrap().team;
        state.pick_player(chosen);
        assert!(state
            .world
            .national_squad(selection)
            .unwrap()
            .contains(chosen));
        // Convocar no cambia el club del jugador.
        assert_eq!(state.world.player(chosen).unwrap().team, club_before);
        // Ya convocado: sale del pool del selector.
        assert!(!state.sorted_players().iter().any(|p| p.id == chosen));
    }

    #[test]
    fn national_squad_screen_has_no_club_actions() {
        use rb_data::international::national_teams;

        let mut state = AppState::sample();
        let selection = national_teams(&state.world)[0].team;
        state.selected_team = Some(selection);
        state.navigate(Screen::TeamSquad);
        let labels: Vec<String> = state
            .menu_items()
            .into_iter()
            .map(|item| item.label)
            .collect();
        assert!(labels.iter().any(|label| label.contains("Convocar")));
        assert!(labels.iter().any(|label| label.contains("Auto-convocar")));
        assert!(!labels.iter().any(|label| label.contains("Crear jugador")));
        assert!(!labels
            .iter()
            .any(|label| label.contains("Fichar agente libre")));
    }

    #[test]
    fn friendly_does_not_touch_the_tournament_injury_book() {
        use crate::contracts::{Injury, InjuryKind};

        let mut state = AppState::sample();
        let team = state.friendly_home.expect("hay equipo local");
        let player = state.world.team(team).unwrap().squad[0];
        state.tournament_injuries.register(
            team,
            player,
            Injury {
                kind: InjuryKind::Knock,
                matches_out: 2,
            },
        );
        let before = state.tournament_injuries.clone();
        state.run_command(Command::PlayFriendly);
        assert_eq!(
            state.tournament_injuries, before,
            "el amistoso no toca el parte médico del torneo"
        );
    }

    #[test]
    fn local_tournament_uses_its_own_injury_book() {
        use crate::contracts::{Injury, InjuryKind};

        let mut state = AppState::sample();
        let team = state.local.spec.players[0].team;
        let player = state.world.team(team).unwrap().squad[0];
        state.tournament_injuries.register(
            team,
            player,
            Injury {
                kind: InjuryKind::Muscle,
                matches_out: 3,
            },
        );
        let window_book = state.tournament_injuries.clone();
        state.run_command(Command::LocalStart);
        // El torneo local ya no toca el parte médico de la competición en
        // ventana: cada modo guarda el suyo.
        assert_eq!(state.tournament_injuries, window_book);
        assert!(
            state
                .local
                .state
                .as_ref()
                .expect("el torneo quedó iniciado")
                .injuries
                .is_empty(),
            "un torneo nuevo arranca sin bajas"
        );
    }

    #[test]
    fn window_friendly_applies_party_rules_and_series() {
        let mut state = AppState::sample();
        let home = state.friendly_home.expect("hay equipo local");
        let away = state.friendly_away.expect("hay equipo visitante");
        // Reglas party: serie al mejor de 3, sin offside y balón liviano.
        state.party.rules.best_of = 3;
        state.party.rules.offside = false;
        state.party.rules.ball = rb_sim::BallPreset::Light;
        let (h, a, modifiers) = state.prepare_friendly_window(11).expect("se prepara");
        assert_eq!((h, a), (home, away));
        assert!(modifiers.offside_disabled(), "regla party sin offside");
        assert_eq!(modifiers.ball_preset, Some(rb_sim::BallPreset::Light));
        assert!(state.party.series.is_some(), "la serie quedó armada");
        assert_eq!(
            state.party.score_line().unwrap(),
            "Serie al mejor de 3: 0 - 0 · próximos: 1"
        );
        // Ganar el primer partido avanza la serie.
        let line = state.finish_friendly_window(h, a, 2, 1).unwrap();
        assert!(line.contains("1 - 0"), "{line}");
        assert_eq!(state.party.series.as_ref().unwrap().wins_home, 1);
        // Un empate no define ganador: la serie no avanza y se informa.
        let line = state.finish_friendly_window(h, a, 1, 1).unwrap();
        assert!(line.starts_with("serie:"), "{line}");
        assert_eq!(state.party.series.as_ref().unwrap().wins_home, 1);
        // La segunda victoria cierra la serie (2 de 3).
        let line = state.finish_friendly_window(h, a, 3, 0).unwrap();
        assert!(line.contains("Serie terminada"), "{line}");
        assert_eq!(state.party.champion(), Some(home));
    }

    #[test]
    fn window_friendly_without_series_does_not_create_one() {
        let mut state = AppState::sample();
        let home = state.friendly_home.expect("hay equipo local");
        let away = state.friendly_away.expect("hay equipo visitante");
        state.party.rules.best_of = 1;
        let (h, a, modifiers) = state.prepare_friendly_window(5).expect("se prepara");
        assert_eq!((h, a), (home, away));
        assert_eq!(modifiers, rb_sim::MatchModifiers::standard());
        assert!(state.party.series.is_none(), "partido único no arma serie");
        assert_eq!(state.finish_friendly_window(h, a, 1, 0), None);
    }

    #[test]
    fn window_friendly_random_teams_uses_the_party_draw() {
        let mut state = AppState::sample();
        state.party.rules.random_teams = true;
        let (home, away, _) = state.prepare_friendly_window(99).expect("se prepara");
        assert_ne!(home, away);
        assert_eq!(
            (home, away),
            crate::party::random_teams(&state.world, 99).unwrap()
        );
        assert_eq!(state.friendly_home, Some(home));
        assert_eq!(state.friendly_away, Some(away));
    }
}
