//! Modelo visual del hub de menús: tarjetas, grilla, foco y transición.
//!
//! Es lógica pura (sin dibujo): traduce los ítems de menú a tarjetas con tipo
//! visual y texto breve, y resuelve la geometría de la grilla, el hit-test y la
//! navegación para que el frontend solo pinte.

use crate::screen::{Action, Command, MenuItem, PickTarget, Screen};

// ---------------------------------------------------------------------------
// Tarjetas
// ---------------------------------------------------------------------------

/// Tipo visual de una tarjeta: el frontend elige ícono y color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    Play,
    Team,
    Player,
    Competition,
    Career,
    Legend,
    Training,
    Editor,
    Settings,
    Save,
    Exit,
    Back,
    Home,
    Market,
    Contract,
    Stats,
    Calendar,
    Controls,
    Display,
    Audio,
    Search,
    Sort,
    Edit,
    Confirm,
    Generic,
    Heading,
}

impl CardKind {
    /// `true` para encabezados de grupo: se muestran pero no se navegan.
    pub fn is_heading(self) -> bool {
        matches!(self, CardKind::Heading)
    }

    /// Texto breve de apoyo cuando no hay una pista más específica.
    pub fn hint(self) -> &'static str {
        match self {
            CardKind::Play => "Jugá un partido",
            CardKind::Team => "Equipos y planteles",
            CardKind::Player => "Jugadores",
            CardKind::Competition => "Torneos y copas",
            CardKind::Career => "Tu carrera como técnico",
            CardKind::Legend => "Creá tu jugador",
            CardKind::Training => "Práctica y mejora",
            CardKind::Editor => "Editá el mundo",
            CardKind::Settings => "Preferencias",
            CardKind::Save => "Partidas guardadas",
            CardKind::Exit => "Cerrar el juego",
            CardKind::Back => "Volver",
            CardKind::Home => "Menú principal",
            CardKind::Market => "Mercado de pases",
            CardKind::Contract => "Contratos y salarios",
            CardKind::Stats => "Números y tablas",
            CardKind::Calendar => "Fechas y calendario",
            CardKind::Controls => "Dispositivos y teclas",
            CardKind::Display => "Pantalla",
            CardKind::Audio => "Sonido",
            CardKind::Search => "Filtrar",
            CardKind::Sort => "Ordenar",
            CardKind::Edit => "Modificar",
            CardKind::Confirm => "Confirmar",
            CardKind::Generic => "Abrir",
            CardKind::Heading => "",
        }
    }
}

/// Ítem de menú ya traducido a una tarjeta visual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuCard {
    /// Índice absoluto dentro del menú original (incluye encabezados).
    pub index: usize,
    pub label: String,
    pub hint: String,
    pub kind: CardKind,
}

impl MenuCard {
    pub fn is_heading(&self) -> bool {
        self.kind.is_heading()
    }
}

/// Limpia prefijos de selección/numeración del label original.
fn clean_label(label: &str) -> String {
    let trimmed = label.trim().trim_start_matches('>').trim_start();
    trimmed.to_string()
}

/// Traduce todos los ítems de un menú a tarjetas con el mismo índice.
pub fn cards_from_menu(items: &[MenuItem]) -> Vec<MenuCard> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| MenuCard {
            index,
            label: clean_label(&item.label),
            hint: item
                .hint
                .clone()
                .unwrap_or_else(|| hint_for_action(&item.action).to_string()),
            kind: kind_for_action(&item.action),
        })
        .collect()
}

/// Tipo visual que corresponde a una acción.
pub fn kind_for_action(action: &Action) -> CardKind {
    match action {
        Action::Navigate(screen) => kind_for_screen(*screen),
        Action::Back => CardKind::Back,
        Action::Home => CardKind::Home,
        Action::Quit => CardKind::Exit,
        Action::Prompt(_) => CardKind::Edit,
        Action::Pick(target) => match target {
            PickTarget::None => CardKind::Generic,
            _ => CardKind::Team,
        },
        Action::OpenTeam(_) | Action::PickTeam(_) => CardKind::Team,
        Action::OpenPlayer(_) | Action::PickPlayer(_) => CardKind::Player,
        Action::OpenCompetition(_) | Action::PickerDivision(_) => CardKind::Competition,
        Action::PickerCountry(_) => CardKind::Team,
        Action::Heading => CardKind::Heading,
        Action::Run(command) => kind_for_command(command),
    }
}

/// Tipo visual de una pantalla destino.
pub fn kind_for_screen(screen: Screen) -> CardKind {
    match screen {
        Screen::MainMenu => CardKind::Home,
        Screen::FriendlySetup
        | Screen::ControlsSetup
        | Screen::PartyRules
        | Screen::MatchResult => CardKind::Play,
        Screen::CompetitionMenu
        | Screen::CompetitionDetail
        | Screen::CompetitionTeams
        | Screen::CompetitionRules
        | Screen::CompetitionResult
        | Screen::CustomCompetitionEditor
        | Screen::CompetitionEditor
        | Screen::ScenarioCatalog
        | Screen::ScenarioDetail
        | Screen::ScenarioMatch
        | Screen::ScenarioResult
        | Screen::DraftSetup
        | Screen::DraftBoard
        | Screen::DraftTournament
        | Screen::LadderHub
        | Screen::LocalSetup
        | Screen::LocalTable => CardKind::Competition,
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
        | Screen::CareerNational => CardKind::Career,
        Screen::LegendSetup
        | Screen::LegendHub
        | Screen::LegendStats
        | Screen::LegendMarket => CardKind::Legend,
        Screen::TrainingMenu
        | Screen::TrainingSession
        | Screen::AcademySetup
        | Screen::AcademySession
        | Screen::AcademyResult => CardKind::Training,
        Screen::Profile => CardKind::Stats,
        Screen::EditorMenu
        | Screen::TeamList
        | Screen::TeamEditor
        | Screen::TeamSquad
        | Screen::PlayerList
        | Screen::PlayerEditor
        | Screen::PlayerAttributes => CardKind::Editor,
        Screen::Settings => CardKind::Settings,
        Screen::SaveLoad => CardKind::Save,
        Screen::TeamPicker => CardKind::Team,
        Screen::PlayerPicker => CardKind::Player,
    }
}

/// Tipo visual de un comando inmediato.
pub fn kind_for_command(command: &Command) -> CardKind {
    match command {
        Command::PlayFriendly
        | Command::CycleFriendlyFormat
        | Command::CycleMatchMode
        | Command::CycleSlotDevice(_)
        | Command::OpenPadMapping
        | Command::CyclePartyRule(_)
        | Command::RandomizeFriendlyTeams
        | Command::ResetPartySeries => CardKind::Play,
        Command::PlayCompetition(_)
        | Command::DeleteCompetition(_)
        | Command::AddAllTeamsToCompetition(_)
        | Command::RemoveTeamFromCompetition(_, _)
        | Command::AddAllTeamsToCustom
        | Command::ClearCustomTeams
        | Command::CommitCustomCompetition
        | Command::NewCustomCompetition
        | Command::NewLeague
        | Command::NewCup
        | Command::OpenScenario(_)
        | Command::PlayScenario
        | Command::SimulateScenario
        | Command::DraftCycleCompetition(_)
        | Command::DraftCycleLevel(_, _)
        | Command::DraftCycleBudget
        | Command::DraftCycleFormation
        | Command::DraftToggleHumanFirst
        | Command::DraftStart
        | Command::DraftLoad
        | Command::DraftPick(_)
        | Command::DraftBestPick
        | Command::DraftCyclePositionFilter
        | Command::DraftBuildTournament(_)
        | Command::DraftPlayTournament
        | Command::DraftSimulateTournament
        | Command::LadderStart
        | Command::LadderPlayNext
        | Command::LadderCloseSeason
        | Command::LocalCycleFormat
        | Command::LocalCycleHumans(_)
        | Command::LocalCycleAiFill
        | Command::LocalCycleLegs
        | Command::LocalStart
        | Command::LocalPlayNext
        | Command::LocalPlayRound => CardKind::Competition,
        Command::StartCareer
        | Command::AdvanceCareerRound
        | Command::SimulateCareerSeason
        | Command::NewCareerSeason
        | Command::SignCareerTarget(_)
        | Command::SellCareerPlayer(_)
        | Command::RenewCareerContract(_)
        | Command::AcceptCareerOffer(_)
        | Command::RejectCareerOffer(_)
        | Command::CounterCareerOffer(_)
        | Command::NegotiateCareerTransfer(_)
        | Command::AcceptCareerTransferCounter(_)
        | Command::RequestCareerLoan(_)
        | Command::NegotiateCareerRenewal(_)
        | Command::AcceptCareerRenewal(_)
        | Command::RenewManagerContract
        | Command::AcceptCareerJob(_)
        | Command::DeclineCareerJobs
        | Command::CycleCareerTraining
        | Command::CycleIndividualFocus(_)
        | Command::CycleIndividualIntensity(_)
        | Command::CycleIndividualAbility(_)
        | Command::CancelIndividualTraining(_)
        | Command::ClearCompletedIndividualTraining
        | Command::CareerTalk(_, _)
        | Command::AcceptNationalOffer(_)
        | Command::DeclineNationalOffers
        | Command::AutoCallUp(_)
        | Command::RemoveCallUp(_, _)
        | Command::ConfirmNationalSquad(_)
        | Command::EndCareer
        | Command::LoadCareer(_) => CardKind::Career,
        Command::StartLegend
        | Command::AdvanceLegendRound
        | Command::SimulateLegendSeason
        | Command::NewLegendSeason
        | Command::AcceptLegendOffer(_)
        | Command::StayLegendClub
        | Command::RenewLegendContract
        | Command::RetireLegend
        | Command::ResetLegend
        | Command::LoadLegend(_) => CardKind::Legend,
        Command::RunTraining(_)
        | Command::TrainingAttempt
        | Command::ResetTraining
        | Command::CycleAcademy(_, _)
        | Command::StartAcademy
        | Command::FinishAcademy
        | Command::RestartAcademy => CardKind::Training,
        Command::ValidateWorld => CardKind::Editor,
        Command::LoadSave(_)
        | Command::DeleteSave(_)
        | Command::RefreshSaves
        | Command::DraftSave
        | Command::LadderSave
        | Command::LadderLoad
        | Command::LocalSave
        | Command::LocalLoad => CardKind::Save,
        Command::CyclePickerSort => CardKind::Sort,
        Command::ClearPickerFilter => CardKind::Search,
        Command::ToggleCoach(_) => CardKind::Settings,
        Command::DeleteTeam(_) | Command::DeletePlayer(_) | Command::ReleasePlayer(_) => {
            CardKind::Edit
        }
    }
}

/// Pista corta para una acción.
pub fn hint_for_action(action: &Action) -> &'static str {
    match action {
        Action::Navigate(screen) => hint_for_screen(*screen),
        Action::Back => "Volver a la pantalla anterior",
        Action::Home => "Ir al menú principal",
        Action::Quit => "Cerrar el juego",
        Action::Prompt(_) => "Editar el valor",
        Action::Pick(_) => "Elegir equipo o jugador",
        Action::OpenTeam(_) => "Abrir la ficha del club",
        Action::OpenPlayer(_) => "Abrir la ficha del jugador",
        Action::OpenCompetition(_) => "Abrir la competición",
        Action::PickTeam(_) => "Elegir este club",
        Action::PickPlayer(_) => "Elegir este jugador",
        Action::PickerCountry(_) => "Entrar al país",
        Action::PickerDivision(_) => "Entrar a la división",
        Action::Heading => "",
        Action::Run(command) => hint_for_command(command),
    }
}

/// Pista corta para una pantalla.
pub fn hint_for_screen(screen: Screen) -> &'static str {
    match screen {
        Screen::MainMenu => "Volver al inicio",
        Screen::FriendlySetup => "Jugá un amistoso rápido",
        Screen::ControlsSetup => "Asigná dispositivos y teclas",
        Screen::PartyRules => "Serie, sorteo y reglas de casa",
        Screen::MatchResult => "Mirá el resultado",
        Screen::CompetitionMenu => "Ligas, copas y torneos",
        Screen::CompetitionDetail => "Fixture y tabla",
        Screen::CompetitionTeams => "Equipos inscriptos",
        Screen::CompetitionRules => "Reglas y formato",
        Screen::CompetitionResult => "Resultado del torneo",
        Screen::CustomCompetitionEditor => "Armá tu propio torneo",
        Screen::CompetitionEditor => "Editá las competiciones",
        Screen::CareerSetup => "Empezá una carrera",
        Screen::CareerHub => "Tu club y tu temporada",
        Screen::CareerTable => "Tabla de posiciones",
        Screen::CareerMarket => "Altas y bajas",
        Screen::CareerSquad => "Plantel y roles",
        Screen::CareerContracts => "Contratos y salarios",
        Screen::CareerHistory => "Palmarés e historial",
        Screen::CareerJobs => "Ofertas de trabajo",
        Screen::CareerAcademy => "Cantera y desarrollo",
        Screen::CareerWeek => "Semana de trabajo",
        Screen::CareerTraining => "Planes individuales por jugador",
        Screen::CareerNational => "Convocatoria de selección",
        Screen::LegendSetup => "Creá tu jugador",
        Screen::LegendHub => "Tu carrera como jugador",
        Screen::LegendStats => "Estadísticas de la leyenda",
        Screen::LegendMarket => "Mercado de pases",
        Screen::TrainingMenu => "Elegí un ejercicio",
        Screen::TrainingSession => "Sesión de entrenamiento",
        Screen::AcademySetup => "Configurá la academia",
        Screen::AcademySession => "Sesión de academia",
        Screen::AcademyResult => "Medalla y estrellas",
        Screen::ScenarioCatalog => "Desafíos de práctica",
        Screen::ScenarioDetail => "Objetivo, estrellas y código",
        Screen::ScenarioMatch => "Escenario en curso",
        Screen::ScenarioResult => "Estrellas del escenario",
        Screen::DraftSetup => "Configurá el draft",
        Screen::DraftBoard => "Tablero de elección",
        Screen::DraftTournament => "Torneo posterior al draft",
        Screen::LadderHub => "Escalera por divisiones",
        Screen::LocalSetup => "Armá el torneo local",
        Screen::LocalTable => "Tabla y llaves",
        Screen::Profile => "Medallas, récords y estadísticas",
        Screen::EditorMenu => "Editá equipos, jugadores y torneos",
        Screen::TeamList => "Todos los clubes",
        Screen::TeamEditor => "Datos del club",
        Screen::TeamSquad => "Plantilla del club",
        Screen::PlayerList => "Todos los jugadores",
        Screen::PlayerEditor => "Datos del jugador",
        Screen::PlayerAttributes => "Atributos del jugador",
        Screen::Settings => "Preferencias y control",
        Screen::SaveLoad => "Partidas guardadas",
        Screen::TeamPicker => "Elegí un equipo",
        Screen::PlayerPicker => "Elegí un jugador",
    }
}

/// Pista corta para un comando.
pub fn hint_for_command(command: &Command) -> &'static str {
    match command {
        Command::PlayFriendly => "Jugá el amistoso",
        Command::CycleMatchMode => "Cambiá el modo de juego",
        Command::CycleSlotDevice(_) => "Cambiá el dispositivo",
        Command::OpenPadMapping => "Configurá los botones del joystick",
        Command::CyclePartyRule(_) => "Cambiá la regla party",
        Command::RandomizeFriendlyTeams => "Sorteá los equipos",
        Command::ResetPartySeries => "Reiniciá la serie",
        Command::PlayCompetition(_) => "Jugá la competición",
        Command::DeleteTeam(_) => "Borrar el equipo",
        Command::DeletePlayer(_) => "Borrar el jugador",
        Command::ReleasePlayer(_) => "Liberar al jugador",
        Command::RunTraining(_) => "Empezá el ejercicio",
        Command::CycleAcademy(_, _) => "Cambiá la opción",
        Command::StartAcademy => "Empezá la sesión",
        Command::FinishAcademy => "Terminá y guardá la medalla",
        Command::RestartAcademy => "Reiniciá la sesión",
        Command::OpenScenario(_) => "Abrí el escenario",
        Command::PlayScenario => "Jugá el escenario",
        Command::SimulateScenario => "Simulá y evaluá",
        Command::DeleteCompetition(_) => "Borrar la competición",
        Command::AddAllTeamsToCompetition(_) => "Sumá todos los equipos",
        Command::RemoveTeamFromCompetition(_, _) => "Quitá el equipo",
        Command::AddAllTeamsToCustom => "Sumá todos los equipos",
        Command::ClearCustomTeams => "Vaciá la lista",
        Command::CommitCustomCompetition => "Crear la competición",
        Command::NewCustomCompetition => "Nueva competición",
        Command::NewLeague => "Nueva liga",
        Command::NewCup => "Nueva copa",
        Command::StartCareer => "Arrancá la carrera",
        Command::AdvanceCareerRound => "Jugá la fecha",
        Command::SimulateCareerSeason => "Simulá la temporada",
        Command::NewCareerSeason => "Nueva temporada",
        Command::SignCareerTarget(_) => "Fichá al jugador",
        Command::SellCareerPlayer(_) => "Vendé al jugador",
        Command::RenewCareerContract(_) => "Renová el contrato",
        Command::AcceptCareerOffer(_) => "Aceptá la oferta",
        Command::RejectCareerOffer(_) => "Rechazá la oferta",
        Command::CounterCareerOffer(_) => "Pedí más dinero",
        Command::NegotiateCareerTransfer(_) => "Negociá el fichaje",
        Command::AcceptCareerTransferCounter(_) => "Cerrá el fichaje",
        Command::RequestCareerLoan(_) => "Pedí una cesión",
        Command::NegotiateCareerRenewal(_) => "Negociá la renovación",
        Command::AcceptCareerRenewal(_) => "Aceptá el pedido",
        Command::RenewManagerContract => "Renová tu contrato",
        Command::AcceptCareerJob(_) => "Aceptá la oferta",
        Command::DeclineCareerJobs => "Rechazá las ofertas",
        Command::CycleCareerTraining => "Cambiá el enfoque semanal",
        Command::CycleIndividualFocus(_) => "Cambiá el foco del plan",
        Command::CycleIndividualIntensity(_) => "Cambiá la intensidad",
        Command::CycleIndividualAbility(_) => "Cambiá la habilidad objetivo",
        Command::CancelIndividualTraining(_) => "Cancelá el plan",
        Command::ClearCompletedIndividualTraining => "Quitá los planes completados",
        Command::CareerTalk(_, _) => "Hablá con el plantel",
        Command::AcceptNationalOffer(_) => "Aceptá la selección",
        Command::DeclineNationalOffers => "Rechazá las selecciones",
        Command::AutoCallUp(_) => "Armá la convocatoria automática",
        Command::RemoveCallUp(_, _) => "Quitá al convocado",
        Command::ConfirmNationalSquad(_) => "Confirmá la convocatoria",
        Command::EndCareer => "Terminá la carrera",
        Command::StartLegend => "Arrancá la leyenda",
        Command::AdvanceLegendRound => "Jugá la fecha",
        Command::SimulateLegendSeason => "Simulá la temporada",
        Command::NewLegendSeason => "Nueva temporada",
        Command::AcceptLegendOffer(_) => "Aceptá la oferta",
        Command::StayLegendClub => "Quedate en el club",
        Command::RenewLegendContract => "Renová el contrato",
        Command::RetireLegend => "Retirate",
        Command::ResetLegend => "Reiniciá la leyenda",
        Command::LoadLegend(_) => "Cargá la leyenda",
        Command::TrainingAttempt => "Intentá el ejercicio",
        Command::ResetTraining => "Reiniciá la sesión",
        Command::ValidateWorld => "Validá el mundo",
        Command::LoadSave(_) => "Cargá la partida",
        Command::DeleteSave(_) => "Borrá la partida",
        Command::RefreshSaves => "Actualizá la lista",
        Command::CyclePickerSort => "Cambiá el orden",
        Command::ClearPickerFilter => "Limpiá el filtro",
        Command::ToggleCoach(_) => "Activá el entrenador rival",
        Command::LoadCareer(_) => "Cargá la carrera",
        Command::CycleFriendlyFormat => "Cambiá el formato (11v11 o 4v4)",
        Command::DraftCycleCompetition(_) => "Cambiá la liga del pool",
        Command::DraftCycleLevel(_, _) => "Ajustá el nivel del pool",
        Command::DraftCycleBudget => "Cambiá el presupuesto",
        Command::DraftCycleFormation => "Cambiá la formación",
        Command::DraftToggleHumanFirst => "Cambiá quién elige primero",
        Command::DraftStart => "Arrancá el draft",
        Command::DraftLoad => "Reanudá el draft guardado",
        Command::DraftPick(_) => "Elegí este jugador",
        Command::DraftBestPick => "Elegí el mejor disponible",
        Command::DraftCyclePositionFilter => "Filtrá por puesto",
        Command::DraftSave => "Guardá el draft",
        Command::DraftBuildTournament(_) => "Armá el torneo posterior",
        Command::DraftPlayTournament => "Jugá la ronda actual",
        Command::DraftSimulateTournament => "Simulá el torneo",
        Command::LadderStart => "Arrancá una escalera",
        Command::LadderPlayNext => "Jugá el próximo partido",
        Command::LadderCloseSeason => "Cerrá la temporada",
        Command::LadderSave => "Guardá la escalera",
        Command::LadderLoad => "Cargá la escalera",
        Command::LocalCycleFormat => "Cambiá el formato",
        Command::LocalCycleHumans(_) => "Sumá o restá humanos",
        Command::LocalCycleAiFill => "Completá con equipos IA",
        Command::LocalCycleLegs => "Ida y vuelta sí o no",
        Command::LocalStart => "Arrancá el torneo",
        Command::LocalPlayNext => "Jugá el próximo partido",
        Command::LocalPlayRound => "Jugá la fecha",
        Command::LocalSave => "Guardá el torneo",
        Command::LocalLoad => "Cargá el torneo",
    }
}

// ---------------------------------------------------------------------------
// Geometría
// ---------------------------------------------------------------------------

/// Rectángulo en píxeles de pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self {
            x,
            y,
            w: w.max(0),
            h: h.max(0),
        }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    pub fn intersects(&self, other: Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// Encoge el rectángulo `margin` píxeles por lado (nunca por debajo de 0).
    pub fn inset(&self, margin: i32) -> Rect {
        Rect::new(
            self.x + margin,
            self.y + margin,
            (self.w - margin * 2).max(0),
            (self.h - margin * 2).max(0),
        )
    }
}

/// Grilla de tarjetas clickeables dentro de un área.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardGrid {
    pub area: Rect,
    pub cols: usize,
    pub gap: i32,
    pub cards: Vec<Rect>,
}

impl CardGrid {
    /// Distribuye `count` tarjetas en `area`.
    ///
    /// Las columnas salen del ancho mínimo de tarjeta y se limitan a
    /// `max_cols`; el alto de fila se acota para que todo entre en el área.
    pub fn layout(
        count: usize,
        area: Rect,
        min_card_width: i32,
        card_height: i32,
        max_cols: usize,
        gap: i32,
    ) -> Self {
        let gap = gap.max(0);
        if count == 0 || area.w <= 0 || area.h <= 0 {
            return Self {
                area,
                cols: 0,
                gap,
                cards: Vec::new(),
            };
        }
        let min_card_width = min_card_width.max(24);
        let max_cols = max_cols.max(1);
        let cols = (((area.w + gap) / (min_card_width + gap)).max(1) as usize)
            .min(max_cols)
            .min(count);
        let card_w = ((area.w - gap * (cols as i32 - 1)) / cols as i32).max(1);
        let rows = count.div_ceil(cols);
        let row_h = ((area.h - gap * (rows as i32 - 1)) / rows as i32)
            .max(1)
            .min(card_height.max(1));
        let mut cards = Vec::with_capacity(count);
        for index in 0..count {
            let col = (index % cols) as i32;
            let row = (index / cols) as i32;
            cards.push(Rect::new(
                area.x + col * (card_w + gap),
                area.y + row * (row_h + gap),
                card_w,
                row_h,
            ));
        }
        Self {
            area,
            cols,
            gap,
            cards,
        }
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// Índice de la tarjeta bajo `(x, y)`, si hay alguna.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        self.cards.iter().position(|card| card.contains(x, y))
    }

    /// Fila de una tarjeta.
    pub fn row_of(&self, index: usize) -> usize {
        index.checked_div(self.cols).unwrap_or(0)
    }

    /// Avanza `delta` posiciones salteando las tarjetas deshabilitadas, con
    /// vuelta. Si todas están deshabilitadas devuelve la actual acotada.
    pub fn step(&self, current: usize, delta: isize, enabled: &[bool]) -> usize {
        let n = self.cards.len();
        if n == 0 {
            return 0;
        }
        let current = current.min(n - 1);
        if delta == 0 {
            return if enabled.get(current).copied().unwrap_or(true) {
                current
            } else {
                self.step(current, 1, enabled)
            };
        }
        let direction = delta.signum();
        let mut index = current as isize;
        for _ in 0..n {
            index = (index + direction).rem_euclid(n as isize);
            let candidate = index as usize;
            if enabled.get(candidate).copied().unwrap_or(true) {
                return candidate;
            }
        }
        current
    }

    /// Desplazamiento en grilla: `dx` dentro de la fila y `dy` entre filas.
    pub fn grid_step(
        &self,
        current: usize,
        dx: isize,
        dy: isize,
        enabled: &[bool],
    ) -> usize {
        let n = self.cards.len();
        if n == 0 {
            return 0;
        }
        let current = current.min(n - 1);
        if dx != 0 && dy != 0 {
            let target = self.step(current, dy * self.cols.max(1) as isize, enabled);
            return self.step(target, dx, enabled);
        }
        if dx != 0 {
            let row = self.row_of(current);
            let row_start = row * self.cols.max(1);
            let row_end = ((row + 1) * self.cols.max(1)).min(n);
            let row_len = (row_end - row_start) as isize;
            if row_len <= 0 {
                return current;
            }
            let within = (current - row_start) as isize;
            let mut offset = within;
            for _ in 0..row_len {
                offset = (offset + dx.signum()).rem_euclid(row_len);
                let candidate = row_start + offset as usize;
                if enabled.get(candidate).copied().unwrap_or(true) {
                    return candidate;
                }
            }
            return current;
        }
        if dy != 0 {
            let cols = self.cols.max(1);
            let rows = n.div_ceil(cols);
            let row = self.row_of(current);
            let col = current % cols;
            let mut target_row = row as isize;
            for _ in 0..rows {
                target_row = (target_row + dy.signum()).rem_euclid(rows as isize);
                let candidate = (target_row as usize * cols + col).min(n - 1);
                if enabled.get(candidate).copied().unwrap_or(true) {
                    return candidate;
                }
            }
            return current;
        }
        current
    }
}

// ---------------------------------------------------------------------------
// Foco y transición
// ---------------------------------------------------------------------------

/// Rastro del foco: recuerda de dónde vino para animar el desplazamiento.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusTrail {
    pub current: usize,
    pub previous: usize,
    pub changed_at: f32,
}

impl FocusTrail {
    pub fn new(index: usize) -> Self {
        Self {
            current: index,
            previous: index,
            changed_at: 0.0,
        }
    }

    /// Mueve el foco; devuelve `true` si cambió.
    pub fn focus(&mut self, index: usize, time: f32) -> bool {
        if index == self.current {
            return false;
        }
        self.previous = self.current;
        self.current = index;
        self.changed_at = time;
        true
    }

    /// Progreso 0..1 de la animación de cambio de foco.
    pub fn progress(&self, time: f32, duration: f32) -> f32 {
        if duration <= 0.0 {
            return 1.0;
        }
        ((time - self.changed_at) / duration).clamp(0.0, 1.0)
    }
}

/// Transición entre pantallas: guarda desde cuándo se muestra la actual.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuTransition {
    pub screen: Screen,
    pub started_at: f32,
}

impl MenuTransition {
    pub fn new(screen: Screen, time: f32) -> Self {
        Self {
            screen,
            started_at: time,
        }
    }

    /// Cambia de pantalla si hace falta; devuelve `true` si hubo cambio.
    pub fn update(&mut self, screen: Screen, time: f32) -> bool {
        if screen == self.screen {
            return false;
        }
        self.screen = screen;
        self.started_at = time;
        true
    }

    /// Progreso 0..1 de la transición hacia la pantalla actual.
    pub fn progress(&self, time: f32, duration: f32) -> f32 {
        if duration <= 0.0 {
            return 1.0;
        }
        ((time - self.started_at) / duration).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::AppState;

    fn main_cards() -> Vec<MenuCard> {
        let state = AppState::sample();
        cards_from_menu(&state.menu_items())
    }

    #[test]
    fn main_menu_cards_are_visual_and_indexed() {
        let cards = main_cards();
        assert!(cards.len() >= 10);
        let kinds: Vec<CardKind> = cards.iter().map(|card| card.kind).collect();
        assert_eq!(
            kinds,
            &[
                CardKind::Play,
                CardKind::Competition,
                CardKind::Competition,
                CardKind::Competition,
                CardKind::Competition,
                CardKind::Competition,
                CardKind::Career,
                CardKind::Legend,
                CardKind::Training,
                CardKind::Training,
                CardKind::Stats,
                CardKind::Editor,
                CardKind::Settings,
                CardKind::Save,
                CardKind::Exit,
            ]
        );
        for (index, card) in cards.iter().enumerate() {
            assert_eq!(card.index, index, "los índices se preservan");
            assert!(!card.label.is_empty());
            assert!(!card.hint.is_empty(), "{} sin pista", card.label);
            assert!(!card.is_heading());
        }
        assert_eq!(cards[0].label, "Amistoso");
    }

    #[test]
    fn heading_items_are_marked_and_unnavigable() {
        let items = vec![
            MenuItem::new("Grupo", Action::Heading),
            MenuItem::new("Amistoso", Action::Navigate(Screen::FriendlySetup)),
        ];
        let cards = cards_from_menu(&items);
        assert!(cards[0].is_heading());
        assert_eq!(cards[0].hint, "");
        assert!(!cards[1].is_heading());
    }

    #[test]
    fn rect_geometry() {
        let rect = Rect::new(10, 20, 100, 40);
        assert_eq!(rect.right(), 110);
        assert_eq!(rect.bottom(), 60);
        assert_eq!(rect.center(), (60, 40));
        assert!(rect.contains(10, 20));
        assert!(!rect.contains(110, 40), "borde derecho exclusivo");
        assert!(!rect.contains(50, 60), "borde inferior exclusivo");
        assert_eq!(rect.inset(5), Rect::new(15, 25, 90, 30));
        assert_eq!(rect.inset(60), Rect::new(70, 80, 0, 0));
        assert!(rect.intersects(Rect::new(100, 50, 30, 30)));
        assert!(!rect.intersects(Rect::new(200, 200, 10, 10)));
    }

    #[test]
    fn grid_layout_fits_area_without_overlap() {
        let area = Rect::new(40, 120, 620, 480);
        let grid = CardGrid::layout(9, area, 190, 72, 3, 12);
        assert_eq!(grid.len(), 9);
        assert_eq!(grid.cols, 3);
        for card in &grid.cards {
            assert!(card.x >= area.x && card.y >= area.y);
            assert!(card.right() <= area.right(), "{card:?} fuera del área");
            assert!(card.bottom() <= area.bottom(), "{card:?} fuera del área");
        }
        for i in 0..grid.cards.len() {
            for j in (i + 1)..grid.cards.len() {
                assert!(
                    !grid.cards[i].intersects(grid.cards[j]),
                    "tarjetas {i} y {j} superpuestas"
                );
            }
        }
        // Una sola columna también funciona.
        let single = CardGrid::layout(5, Rect::new(0, 0, 100, 400), 200, 60, 1, 8);
        assert_eq!(single.cols, 1);
        assert!(single.cards.iter().all(|card| card.w == 100));
    }

    #[test]
    fn grid_hit_test_roundtrip() {
        let grid = CardGrid::layout(6, Rect::new(10, 10, 400, 300), 120, 80, 3, 10);
        for (index, card) in grid.cards.iter().enumerate() {
            let (cx, cy) = card.center();
            assert_eq!(grid.hit_test(cx, cy), Some(index));
        }
        assert_eq!(grid.hit_test(-10, -10), None);
        assert_eq!(grid.hit_test(10_000, 10_000), None);
    }

    #[test]
    fn grid_step_skips_disabled_and_wraps() {
        let grid = CardGrid::layout(5, Rect::new(0, 0, 500, 100), 90, 40, 5, 8);
        let enabled = [true, false, true, true, true];
        assert_eq!(grid.step(0, 1, &enabled), 2, "saltea el deshabilitado");
        assert_eq!(grid.step(0, -1, &enabled), 4, "da la vuelta");
        assert_eq!(grid.step(2, -1, &enabled), 0);
        assert_eq!(grid.step(4, 1, &enabled), 0);
        // Todo deshabilitado: no se mueve.
        let none = [false; 5];
        assert_eq!(grid.step(3, 1, &none), 3);
        // Sin tarjetas.
        let empty = CardGrid::layout(0, Rect::new(0, 0, 10, 10), 10, 10, 2, 2);
        assert!(empty.is_empty());
        assert_eq!(empty.hit_test(0, 0), None);
        assert_eq!(empty.step(0, 1, &[]), 0);
    }

    #[test]
    fn grid_step_moves_in_two_axes() {
        let grid = CardGrid::layout(7, Rect::new(0, 0, 600, 300), 190, 80, 3, 10);
        let enabled = [true; 7];
        assert_eq!(grid.cols, 3);
        // Fila 0 -> fila 1 misma columna.
        assert_eq!(grid.grid_step(1, 0, 1, &enabled), 4);
        // Fila 1 -> fila 0.
        assert_eq!(grid.grid_step(4, 0, -1, &enabled), 1);
        // Dentro de la fila.
        assert_eq!(grid.grid_step(3, 1, 0, &enabled), 4);
        assert_eq!(grid.grid_step(3, -1, 0, &enabled), 5, "fila 1 da vuelta");
        // La última fila incompleta se acota.
        assert_eq!(grid.grid_step(5, 0, 1, &enabled), 6);
        assert_eq!(grid.grid_step(6, 0, 1, &enabled), 0, "da la vuelta arriba");
    }

    #[test]
    fn focus_trail_reports_progress() {
        let mut trail = FocusTrail::new(0);
        assert!(!trail.focus(0, 1.0));
        assert!(trail.focus(2, 1.0));
        assert_eq!(trail.current, 2);
        assert_eq!(trail.previous, 0);
        assert_eq!(trail.progress(1.0, 0.25), 0.0);
        assert!((trail.progress(1.125, 0.25) - 0.5).abs() < 0.001);
        assert_eq!(trail.progress(2.0, 0.25), 1.0);
        assert_eq!(trail.progress(2.0, 0.0), 1.0);
    }

    #[test]
    fn transition_tracks_screen_changes() {
        let mut transition = MenuTransition::new(Screen::MainMenu, 4.0);
        assert!(!transition.update(Screen::MainMenu, 4.5));
        assert_eq!(transition.progress(4.5, 0.3), 1.0);
        assert!(transition.update(Screen::Settings, 5.0));
        assert_eq!(transition.screen, Screen::Settings);
        assert_eq!(transition.progress(5.0, 0.3), 0.0);
        assert_eq!(transition.progress(5.3, 0.3), 1.0);
        assert_eq!(transition.progress(9.0, 0.0), 1.0);
    }

    #[test]
    fn every_screen_has_a_hint_and_kind() {
        for screen in crate::screen::ALL_SCREENS {
            assert!(!hint_for_screen(screen).is_empty(), "{screen:?}");
            assert!(!matches!(kind_for_screen(screen), CardKind::Heading));
        }
    }
}
