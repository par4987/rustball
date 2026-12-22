//! Vista textual de cada pantalla.
//!
//! `ScreenView` es el contrato entre la lógica de UI y cualquier frontend:
//! título, líneas de detalle, menú ya numerado, mensaje y prompt pendiente.

use crate::career::Career;
use crate::match_mode::team_strength;
use crate::screen::{AppState, Message, Mode};
use crate::text;

/// Campo pendiente de entrada, listo para mostrar.
#[derive(Debug, Clone, PartialEq)]
pub struct PromptView {
    pub label: String,
    pub current: String,
    pub hint: String,
}

/// Todo lo que un frontend necesita dibujar de una pantalla.
#[derive(Debug, Clone)]
pub struct ScreenView {
    pub title: String,
    pub mode: Mode,
    pub breadcrumb: String,
    pub lines: Vec<String>,
    pub menu: Vec<String>,
    pub message: Option<Message>,
    pub prompt: Option<PromptView>,
    pub footer: String,
}

impl ScreenView {
    /// Render plano (consola, tests, logs).
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&self.title);
        out.push('\n');
        if !self.breadcrumb.is_empty() {
            out.push_str(&self.breadcrumb);
            out.push('\n');
        }
        out.push_str(&text::divider(self.title.chars().count().max(24)));
        out.push('\n');
        for line in &self.lines {
            out.push_str(line);
            out.push('\n');
        }
        if !self.lines.is_empty() {
            out.push('\n');
        }
        for line in &self.menu {
            out.push_str(line);
            out.push('\n');
        }
        if let Some(message) = &self.message {
            out.push('\n');
            out.push_str(if message.error { "✗ " } else { "· " });
            out.push_str(&message.text);
            out.push('\n');
        }
        if let Some(prompt) = &self.prompt {
            out.push('\n');
            out.push_str(&format!(
                "{}: {} ({})\n",
                prompt.label, prompt.current, prompt.hint
            ));
        }
        out.push('\n');
        out.push_str(&self.footer);
        out.push('\n');
        out
    }
}

/// Arma la vista de la pantalla actual.
pub fn build(state: &AppState) -> ScreenView {
    let items = state.menu_items();
    let menu = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            format!(
                "{} {}",
                if index == state.cursor { ">" } else { " " },
                item.label
            )
        })
        .collect();
    let search_prompt = state
        .pending_prompt
        .as_ref()
        .map(|p| p.target == crate::screen::PromptTarget::PickerSearch)
        .unwrap_or(false);
    let prompt = state.pending_prompt.as_ref().map(|p| PromptView {
        label: p.label.clone(),
        current: p.current.clone(),
        hint: if p.target == crate::screen::PromptTarget::PickerSearch {
            "texto a buscar · vacío limpia el filtro".to_string()
        } else {
            p.kind.hint()
        },
    });
    let picker_screen = matches!(
        state.screen,
        crate::screen::Screen::TeamPicker | crate::screen::Screen::PlayerPicker
    );
    let footer = if prompt.is_some() {
        if search_prompt {
            "escribí el texto y enter · vacío = limpiar filtro".to_string()
        } else {
            "escribí el valor y enter · vacío = cancelar".to_string()
        }
    } else if picker_screen {
        "w/s navegar · enter entra al país / elige · b vuelve un nivel · «Buscar» filtra · «Orden» ordena"
            .to_string()
    } else {
        "w/s mover · enter elegir · número atajo · b volver · h inicio · q salir".to_string()
    };
    ScreenView {
        title: state.screen.title().to_string(),
        mode: state.screen.mode(),
        breadcrumb: breadcrumb(state),
        lines: detail_lines(state),
        menu,
        message: state.message.clone(),
        prompt,
        footer,
    }
}

fn breadcrumb(state: &AppState) -> String {
    let mut parts: Vec<String> = state
        .history
        .iter()
        .map(|screen| screen.title().to_string())
        .collect();
    parts.push(state.screen.title().to_string());
    // La rama del selector jerárquico (país › división) se suma al camino.
    let picker = state.picker_breadcrumb();
    if !picker.is_empty() {
        parts.push(picker);
    }
    if parts.len() <= 1 {
        String::new()
    } else {
        parts.join(" › ")
    }
}

fn detail_lines(state: &AppState) -> Vec<String> {
    match state.screen {
        crate::screen::Screen::MainMenu => vec![
            format!(
                "Rustball v{} · mundo: {} · temporada {} · {} equipos · {} competiciones",
                env!("CARGO_PKG_VERSION"),
                state.world.meta.name,
                state.world.meta.season,
                state.world.teams.len(),
                state.world.competitions.len()
            ),
            "Juego de fútbol offline: amistosos, competiciones, carrera, entrenamiento y editor.".into(),
        ],
        crate::screen::Screen::FriendlySetup => {
            let mut lines = Vec::new();
            if let Some(team) = state.friendly_home {
                let lineup = state.lineup(team);
                lines.push(format!(
                    "Local: {} · fuerza {} · formación {} · XI {}",
                    text::team_name(&state.world, team),
                    team_strength(&state.world, team),
                    state
                        .world
                        .team(team)
                        .map(|t| t.tactics.formation.name.clone())
                        .unwrap_or_else(|| "-".into()),
                    lineup.overall(&state.world)
                ));
            }
            if let Some(team) = state.friendly_away {
                let lineup = state.lineup(team);
                lines.push(format!(
                    "Visitante: {} · fuerza {} · formación {} · XI {}",
                    text::team_name(&state.world, team),
                    team_strength(&state.world, team),
                    state
                        .world
                        .team(team)
                        .map(|t| t.tactics.formation.name.clone())
                        .unwrap_or_else(|| "-".into()),
                    lineup.overall(&state.world)
                ));
            }
            lines.push("Reglas de amistoso: 3 cambios, banco de 7.".into());
            lines.push(format!(
                "Formato: {} · {} por lado · cancha {}",
                crate::screen::format_label(state.friendly_format),
                state.friendly_format.per_side(),
                if state.friendly_format.is_small_sided() {
                    "escalada con reglas simplificadas (sin offside)"
                } else {
                    "reglamentaria"
                }
            ));
            lines.push(format!(
                "Modo: {} · {}",
                state.multiplayer.mode().label(),
                state.multiplayer.mode().description()
            ));
            lines.push(format!(
                "Controles: {}",
                state.multiplayer.help_lines().join(" · ")
            ));
            lines.push(
                "La formación y la alineación (once, banco y capitán) se editan antes de jugar."
                    .into(),
            );
            lines.push(
                "Alineación por texto: «auto», «cap <dorsal>» o dorsales separados por coma."
                    .into(),
            );
            lines.push(format!(
                "Party: {} · equipos al azar {} · casa: {}",
                state.party.rules.series_label(),
                if state.party.rules.random_teams {
                    "Sí"
                } else {
                    "No"
                },
                state.party.rules.house_summary()
            ));
            if let Some(score) = state.party.score_line() {
                lines.push(score);
            }
            lines
        }
        crate::screen::Screen::ControlsSetup => {
            let multiplayer = &state.multiplayer;
            let mut lines = vec![
                format!(
                    "Modo: {} · {}",
                    multiplayer.mode().label(),
                    multiplayer.mode().description()
                ),
                format!(
                    "Humanos: {} · ranuras del motor disponibles: {}",
                    multiplayer.human_count(),
                    rb_sim::MAX_HUMAN_SLOTS
                ),
            ];
            lines.extend(multiplayer.help_lines());
            lines.push(
                "Enter en una ranura rota su dispositivo (teclados primero, después gamepads)."
                    .into(),
            );
            lines.push(
                "En co-op y 2v2 dos ranuras comparten equipo: cada una controla un jugador distinto."
                    .into(),
            );
            lines.push(
                "Botones del joystick: remapea cada acción del pad; al elegir una, el próximo botón que presiones se asigna."
                    .into(),
            );
            lines
        }
        crate::screen::Screen::MatchResult => {
            let mut lines = match &state.last_match {
                Some(report) => vec![
                    report.summary(&state.world),
                    format!(
                        "Semilla {} · {}",
                        report.seed,
                        if report.from_sim {
                            "goles del motor rb-sim"
                        } else {
                            "modelo rápido de respaldo"
                        }
                    ),
                ],
                None => vec!["Todavía no jugaste ningún partido.".into()],
            };
            lines.push(format!(
                "Formato del amistoso: {}",
                crate::screen::format_label(state.friendly_format)
            ));
            if let Some(score) = state.party.score_line() {
                lines.push(score);
            }
            if let Some(champion) = state.party.champion() {
                lines.push(format!(
                    "Campeón de la serie: {}",
                    text::team_name(&state.world, champion)
                ));
            }
            lines
        }
        crate::screen::Screen::CompetitionMenu => vec![format!(
            "{} competiciones en el mundo.",
            state.world.competitions.len()
        )],
        crate::screen::Screen::CompetitionDetail => match state.selected_competition {
            Some(id) => competition_lines(state, id),
            None => vec!["No hay competición seleccionada.".into()],
        },
        crate::screen::Screen::CompetitionTeams => match state.selected_competition {
            Some(id) => {
                let teams = state.world.teams_of(id);
                let mut lines = vec![format!("{} equipos inscriptos.", teams.len())];
                for team in teams {
                    lines.push(format!(
                        "· {} ({})",
                        team.name,
                        team.short_name
                    ));
                }
                lines
            }
            None => Vec::new(),
        },
        crate::screen::Screen::CompetitionRules => match state.selected_competition {
            Some(id) => {
                let mut lines = competition_lines(state, id);
                let comp = state.world.competition(id);
                if let Some(comp) = comp {
                    if comp.rules.substitutions > comp.rules.bench_size {
                        lines.push("⚠ Las sustituciones superan el tamaño del banco.".into());
                    }
                }
                lines
            }
            None => Vec::new(),
        },
        crate::screen::Screen::CompetitionResult => match &state.last_competition {
            Some(outcome) => {
                let mut lines = vec![format!(
                    "Campeón: {}",
                    outcome.champion_name(&state.world)
                )];
                for table in &outcome.tables {
                    lines.extend(text::table_lines(&state.world, table));
                    lines.push(String::new());
                }
                if let Some(bracket) = &outcome.bracket {
                    lines.push(format!(
                        "Llave de {} rondas · {} partidos jugados.",
                        bracket.rounds.len(),
                        outcome.matches_played
                    ));
                }
                lines
            }
            None => vec!["No hay resultado de competición.".into()],
        },
        crate::screen::Screen::CustomCompetitionEditor => {
            let spec = &state.custom.spec;
            let mut lines = vec![
                format!(
                    "{} · {} equipos · {} grupo(s) · {} rueda(s)",
                    spec.name,
                    spec.teams.len(),
                    spec.group_count,
                    spec.legs
                ),
                format!(
                    "Reglas: {} cambios, banco {} · {}{}",
                    spec.rules.substitutions,
                    spec.rules.bench_size,
                    if spec.rules.extra_time { "alargue" } else { "sin alargue" },
                    if spec.rules.penalties { " · penales" } else { "" }
                ),
            ];
            let problems = state.custom.validate();
            if problems.is_empty() {
                lines.push("Validación: lista para crear.".into());
            } else {
                for problem in problems {
                    lines.push(format!("⚠ {problem}"));
                }
            }
            lines
        }
        crate::screen::Screen::CareerSetup => {
            let mut lines = Vec::new();
            if let Some(team) = state.career_team {
                lines.push(format!("Equipo: {}", text::team_name(&state.world, team)));
                let competition = state.world.competitions.values().find(|c| {
                    c.is_league() && c.teams.contains(&team)
                });
                lines.push(match competition {
                    Some(competition) => format!(
                        "Liga: {} · {} equipos · {} cambios",
                        competition.name,
                        competition.teams.len(),
                        competition.rules.substitutions
                    ),
                    None => "Ese equipo no está en ninguna liga: agregalo desde el editor."
                        .into(),
                });
            } else {
                lines.push("No hay equipo elegido.".into());
            }
            if !state.career_saves.is_empty() {
                lines.push(format!(
                    "{} carreras guardadas en disco.",
                    state.career_saves.len()
                ));
            }
            lines
        }
        crate::screen::Screen::CareerHub => match &state.career {
            Some(career) => career_lines(state, career),
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerTable => match &state.career {
            Some(career) => {
                let mut lines = text::table_lines(&state.world, &career.table(&state.world));
                lines.insert(
                    0,
                    format!("Temporada {} · fecha {}/{}", career.season, career.round, career.total_rounds()),
                );
                lines
            }
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerMarket => match &state.career {
            Some(career) => {
                let budget = career.budget(&state.world);
                let squad = career.squad_size(&state.world);
                let max_squad = career.max_squad(&state.world);
                let mut lines = vec![
                    format!("Presupuesto: {budget} · plantel {squad}/{max_squad}"),
                    format!(
                        "Ventana: {} · sueldos {} · tope salarial {}",
                        career.transfer_window().label(),
                        career.wage_bill(),
                        career.salary_budget(&state.world)
                    ),
                    format!("Contabilidad: {}", career.market.ledger.summary()),
                ];
                let offers = career.market.pending_offers();
                if offers.is_empty() {
                    lines.push("Sin ofertas entrantes por tus jugadores.".into());
                } else {
                    lines.push(format!("Ofertas entrantes ({}):", offers.len()));
                    for (_, offer) in offers.iter().take(5) {
                        lines.push(format!("· {}", offer.label(&state.world)));
                    }
                }
                for pending in &career.market.pending_transfers {
                    let name = state
                        .world
                        .player(pending.player)
                        .map(|footballer| footballer.name.clone())
                        .unwrap_or_else(|| format!("#{}", pending.player.0));
                    lines.push(format!(
                        "· contraoferta pendiente: {} por {name} (pedían {})",
                        pending.counter, pending.asking
                    ));
                }
                for loan in &career.market.loans {
                    lines.push(format!("· cesión: {}", loan.label(&state.world)));
                }
                if !career.market.news.is_empty() {
                    lines.push("Últimas noticias del mercado:".into());
                    for item in career.market.news.iter().rev().take(4) {
                        lines.push(format!("· {item}"));
                    }
                }
                lines.push(
                    "Fichar es directo; negociar puede bajar el precio y pedir una cesión cuesta menos."
                        .into(),
                );
                lines.push(format!(
                    "Agentes libres disponibles: {}",
                    career.free_agents(&state.world).len()
                ));
                lines
            }
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerSquad => match &state.career {
            Some(career) => {
                let budget = career.budget(&state.world);
                let mut lines = vec![
                    format!(
                        "Plantel {}/{} · presupuesto {budget} · mínimo {}",
                        career.squad_size(&state.world),
                        career.max_squad(&state.world),
                        crate::career::CAREER_MIN_SQUAD
                    ),
                    "Vender libera presupuesto, pero no podés bajar del plantel mínimo."
                        .into(),
                ];
                let mut squad = career.squad_players(&state.world);
                squad.sort_by_key(|id| {
                    std::cmp::Reverse(state.world.player(*id).map(|p| p.overall()).unwrap_or(0))
                });
                for player in squad {
                    if let Some(p) = state.world.player(player) {
                        lines.push(format!(
                            "{} · {} ({}) · edad {} · valor {}",
                            p.name,
                            p.position.short(),
                            p.overall(),
                            p.age,
                            crate::career::player_value(p)
                        ));
                    }
                }
                lines
            }
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerContracts => match &state.career {
            Some(career) => {
                let mut lines = vec![
                    format!(
                        "Presupuesto {} · sueldos {} · tope salarial {}",
                        career.budget(&state.world),
                        career.wage_bill(),
                        career.salary_budget(&state.world)
                    ),
                    format!(
                        "Ingresos {} por temporada · saldo financiero {:+} · ventana: {}",
                        career.season_income(),
                        career.financial_balance(&state.world),
                        career.transfer_window().label()
                    ),
                    format!(
                        "Técnico: {} año(s) de contrato · sueldo {}",
                        career.manager_years, career.manager_wage
                    ),
                    "Renovar paga una prima; negociar puede conseguir mejores condiciones."
                        .into(),
                ];
                let mut squad = career.squad_players(&state.world);
                squad.sort_by_key(|id| {
                    (
                        career
                            .contract_of(*id)
                            .map(|contract| contract.years)
                            .unwrap_or(0),
                        std::cmp::Reverse(
                            state.world.player(*id).map(|p| p.overall()).unwrap_or(0),
                        ),
                    )
                });
                for player in squad {
                    if let Some(footballer) = state.world.player(player) {
                        let contract = career
                            .contract_of(player)
                            .map(|contract| contract.label())
                            .unwrap_or_else(|| "sin contrato · renovación pendiente".into());
                        let status = if !career.status.is_available(player) {
                            " · baja"
                        } else {
                            ""
                        };
                        let pending = career
                            .market
                            .pending_renewal(player)
                            .map(|pending| {
                                format!(" · pide sueldo {}", pending.demand.wage)
                            })
                            .unwrap_or_default();
                        lines.push(format!(
                            "· {} ({}) overall {} · edad {} · {}{}{}",
                            footballer.name,
                            footballer.position.short(),
                            footballer.overall(),
                            footballer.age,
                            contract,
                            status,
                            pending
                        ));
                    }
                }
                lines
            }
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerHistory => match &state.career {
            Some(career) => {
                let mut lines = career.palmares_lines(&state.world);
                lines.push(String::new());
                lines.extend(career.records_lines(&state.world));
                lines.push(String::new());
                if career.history.is_empty() {
                    lines.push("Todavía no cerraste ninguna temporada.".into());
                }
                for summary in &career.history {
                    lines.push(format!("· {}", summary.label(&state.world)));
                    for award in summary.awards.lines(&state.world) {
                        lines.push(format!("   {award}"));
                    }
                }
                lines
            }
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerAcademy => match &state.career {
            Some(career) => career.academy_lines(&state.world),
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerWeek => match &state.career {
            Some(career) => career.week_lines(&state.world),
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerTraining => match &state.career {
            Some(career) => career.individual_training_lines(&state.world),
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerNational => match &state.career {
            Some(career) => crate::national::hub_lines(&state.world, career, &state.lineups),
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::CareerJobs => match &state.career {
            Some(career) => {
                let mut lines = vec![
                    format!(
                        "Técnico de {} · contrato {} año(s) · sueldo {}",
                        text::team_name(&state.world, career.team),
                        career.manager_years,
                        career.manager_wage
                    ),
                    format!("Reputación {} · presupuesto {}", career.reputation, career.budget(&state.world)),
                ];
                if career.job_offers.is_empty() {
                    lines.push("No hay ofertas: seguís en tu club.".into());
                } else {
                    lines.push("Ofertas para la pretemporada (se aceptan antes de la primera fecha):".into());
                    for offer in &career.job_offers {
                        lines.push(format!("· {}", offer.label(&state.world)));
                    }
                }
                lines
            }
            None => vec!["No hay carrera activa.".into()],
        },
        crate::screen::Screen::LegendHub => match &state.legend {
            Some(legend) => legend_hub_lines(state, legend),
            None => vec!["No hay leyenda activa. Creá una en «Ser leyenda».".into()],
        },
        crate::screen::Screen::LegendStats => legend_stats_lines(state),
        crate::screen::Screen::LegendMarket => legend_market_lines(state),
        crate::screen::Screen::LegendSetup => legend_setup_lines(state),
        crate::screen::Screen::TrainingMenu => {
            let mut lines = Vec::new();
            for drill in crate::training::TRAINING_DRILLS {
                lines.push(format!("{}: {}", drill.label(), drill.description()));
            }
            lines
        }
        crate::screen::Screen::TrainingSession => {
            let session = &state.training;
            let player = session
                .player
                .and_then(|id| state.world.player(id))
                .map(|p| format!("{} ({})", p.name, p.position.short()))
                .unwrap_or_else(|| "sin jugador".into());
            let mut lines = vec![
                format!("Ejercicio: {}", session.drill.label()),
                format!("Jugador: {player}"),
                format!(
                    "Intentos: {} · puntos: {} · mejor intento: {}",
                    session.attempts, session.score, session.best
                ),
            ];
            if let Some(attempt) = &session.last {
                lines.push(format!("Último: {} (+{} pts)", attempt.text, attempt.points));
            }
            lines
        }
        crate::screen::Screen::AcademySetup => {
            let setup = &state.academy;
            vec![
                format!(
                    "Ejercicio: {} · dificultad {}",
                    setup.drill.label(),
                    setup.difficulty.label()
                ),
                setup.thresholds_line(),
                setup.best_line(&state.profile),
                "La dirección de la sesión depende de la semilla: la misma configuración se repite igual.".into(),
                "Enter/clic rota el valor de la fila; el botón izquierdo o el hombro van para atrás.".into(),
            ]
        }
        crate::screen::Screen::AcademySession => match &state.academy_session {
            Some(session) => {
                let spec = session.spec();
                let result = session.result();
                let engine = session.engine();
                let mut lines = vec![
                    format!(
                        "Ejercicio: {} · {} · {}",
                        spec.drill.label(),
                        spec.difficulty.label(),
                        match spec.duration {
                            Some(seconds) => format!("{} s", seconds.round() as u32),
                            None => "sin reloj (arena libre)".into(),
                        }
                    ),
                    format!(
                        "Puntaje {} · mejor combo {} · tiempo restante {:.1}s",
                        engine.score, engine.best_combo, engine.time_left
                    ),
                ];
                lines.extend(session.summary());
                if let Some(medal) = result.medal {
                    lines.push(format!(
                        "Medalla proyectada: {} · {} estrella(s)",
                        medal.label(),
                        result.stars
                    ));
                }
                lines.push("«Terminar sesión» guarda el resultado en el perfil.".into());
                lines
            }
            None => vec!["No hay sesión de academia: empezá una desde la configuración.".into()],
        },
        crate::screen::Screen::AcademyResult => match &state.academy_result {
            Some(result) => {
                let mut lines = result.lines();
                lines.push(state.academy.thresholds_line());
                lines.push(format!(
                    "En el perfil: {}",
                    state.academy.best_line(&state.profile)
                ));
                lines
            }
            None => vec!["Todavía no hay resultado de academia.".into()],
        },
        crate::screen::Screen::ScenarioCatalog => {
            let mut lines = vec![format!(
                "{} escenarios disponibles: {} del catálogo{}.",
                state.scenarios.len(),
                state.scenarios.catalog().len(),
                if state.scenarios.custom.is_some() {
                    " + 1 pegado por código"
                } else {
                    ""
                }
            )];
            if let Some(error) = &state.scenarios.code_error {
                lines.push(format!("Último código rechazado: {error}"));
            }
            lines.push(
                "Los códigos RB1-... se comparten y se aceptan desde «Aceptar código».".into(),
            );
            lines
        }
        crate::screen::Screen::ScenarioDetail => match state.scenarios.selected() {
            Some(card) => {
                let mut lines = card.detail_lines();
                match state.profile.scenario_record(&card.id) {
                    Some(record) => lines.push(format!(
                        "Tu récord: {} estrella(s) · {} jugadas · {} completadas",
                        record.best_stars, record.plays, record.completions
                    )),
                    None => {
                        lines.push("Tu récord: todavía no jugaste este escenario.".into())
                    }
                }
                lines
            }
            None => vec!["No hay escenario seleccionado.".into()],
        },
        crate::screen::Screen::ScenarioMatch => match &state.scenario_match {
            Some(scenario) => {
                let engine = scenario.engine();
                let spec = scenario.spec();
                let mut lines = vec![format!(
                    "Minuto {:.0} · marcador {}-{}",
                    engine.minute(),
                    engine.teams[0].score,
                    engine.teams[1].score
                )];
                lines.push(format!(
                    "Objetivo: {} · dificultad {}",
                    spec.objective.label(),
                    spec.difficulty.label()
                ));
                lines.push(format!(
                    "Estrellas: 2 = cumplir el objetivo · 3 = {}",
                    crate::scenarios::star_criteria(spec.objective)[2]
                        .trim_start_matches("3 estrellas: ")
                ));
                let modifiers = engine.modifiers();
                lines.push(format!(
                    "Reglas: offside {} · faltas {} · tarjetas {} · finalización {} · balón {}",
                    if modifiers.offside_enabled { "sí" } else { "no" },
                    if modifiers.fouls_enabled { "sí" } else { "no" },
                    if modifiers.cards_enabled { "sí" } else { "no" },
                    modifiers.win_condition.label(),
                    modifiers
                        .ball_preset
                        .map(|preset| preset.label())
                        .unwrap_or("normal")
                ));
                lines.push(
                    "«Simular partido» corre el resto del partido y evalúa el objetivo.".into(),
                );
                lines
            }
            None => vec!["No hay escenario en curso.".into()],
        },
        crate::screen::Screen::ScenarioResult => match state.scenario_outcome {
            Some(outcome) => {
                let mut lines = vec![
                    format!(
                        "Marcador final {} - {}",
                        outcome.final_score.home_goals, outcome.final_score.away_goals
                    ),
                    format!(
                        "Objetivo {} · {} estrella(s)",
                        if outcome.achieved {
                            "cumplido"
                        } else {
                            "no cumplido"
                        },
                        outcome.stars
                    ),
                ];
                if let Some(card) = state.scenarios.selected() {
                    lines.push(format!("{} · código {}", card.name, card.share_code()));
                    if let Some(record) = state.profile.scenario_record(&card.id) {
                        lines.push(format!(
                            "Récord guardado: {} estrella(s) · {} jugadas",
                            record.best_stars, record.plays
                        ));
                    }
                }
                lines
            }
            None => vec!["Todavía no terminaste un escenario.".into()],
        },
        crate::screen::Screen::DraftSetup => {
            state.draft.setup_lines(&state.world, &state.save_dir)
        }
        crate::screen::Screen::DraftBoard => state.draft.board_lines(),
        crate::screen::Screen::DraftTournament => state.draft.tournament_lines(),
        crate::screen::Screen::LadderHub => state.ladder.lines(&state.world),
        crate::screen::Screen::LocalSetup => state.local.setup_lines(&state.world, &state.save_dir),
        crate::screen::Screen::LocalTable => state.local.table_lines(&state.world),
        crate::screen::Screen::PartyRules => {
            let rules = &state.party.rules;
            let modifiers = rules.modifiers();
            let mut lines = vec![
                format!(
                    "Serie: {} · equipos al azar: {}",
                    rules.series_label(),
                    if rules.random_teams { "Sí" } else { "No" }
                ),
                format!("Reglas de casa: {}", rules.house_summary()),
                format!(
                    "Modificadores: offside {} · faltas {} · tarjetas {} · laterales {} · finalización {} · balón {}",
                    if modifiers.offside_enabled { "sí" } else { "no" },
                    if modifiers.fouls_enabled { "sí" } else { "no" },
                    if modifiers.cards_enabled { "sí" } else { "no" },
                    if modifiers.throw_ins_enabled { "sí" } else { "no" },
                    modifiers.win_condition.label(),
                    modifiers
                        .ball_preset
                        .map(|preset| preset.label())
                        .unwrap_or("normal")
                ),
                "Cada fila del menú rota su valor al activarla.".into(),
            ];
            if let Some(score) = state.party.score_line() {
                lines.push(score);
            }
            lines
        }
        crate::screen::Screen::EditorMenu => {
            let mut lines = vec![format!(
                "Mundo: {} · {} equipos · {} jugadores · {} competiciones",
                state.world.meta.name,
                state.world.teams.len(),
                state.world.players.len(),
                state.world.competitions.len()
            )];
            let problems = state.world.validate();
            if problems.is_empty() {
                lines.push("Integridad: OK".into());
            } else {
                lines.push(format!("Integridad: {} problemas (Validar mundo)", problems.len()));
            }
            lines
        }
        crate::screen::Screen::TeamList => vec![format!(
            "{} equipos · {} jugadores en total.",
            state.world.teams.len(),
            state.world.players.len()
        )],
        crate::screen::Screen::TeamEditor => match state.selected_team.and_then(|id| state.world.team(id)) {
            Some(team) => vec![
                format!(
                    "{} ({}) · {} · {}",
                    team.name, team.short_name, team.city, team.country
                ),
                format!(
                    "Estadio: {} · presupuesto {} · reputación {}",
                    team.stadium, team.budget, team.reputation
                ),
                format!(
                    "Colores: {} / {} · formación {} · {} jugadores",
                    team.colors.primary,
                    team.colors.secondary,
                    team.tactics.formation.name,
                    team.squad.len()
                ),
            ],
            None => vec!["No hay equipo seleccionado.".into()],
        },
        crate::screen::Screen::TeamSquad => match state.selected_team.and_then(|id| state.world.team(id)) {
            Some(team) if rb_data::international::is_national_team(&state.world, team.id) => {
                let mut lines = vec![format!(
                    "{} · selección nacional · convocatoria",
                    team.name
                )];
                lines.extend(crate::national::callup_lines(&state.world, team.id));
                lines.push(String::new());
                lines.extend(crate::national::eligible_lines(&state.world, team.id, 6));
                lines.push(String::new());
                lines.push(format!(
                    "Alineación: {}",
                    state.lineup(team.id).summary(&state.world)
                ));
                lines
            }
            Some(team) => {
                let squad = state.world.players_of(team.id);
                let average = if squad.is_empty() {
                    0
                } else {
                    squad.iter().map(|p| p.overall() as u32).sum::<u32>() / squad.len() as u32
                };
                vec![
                    format!("{} · {} jugadores · promedio {}", team.name, squad.len(), average),
                    "Los agentes libres se fichan desde acá; los jugadores se editan al elegirlos."
                        .into(),
                ]
            }
            None => vec!["No hay equipo seleccionado.".into()],
        },
        crate::screen::Screen::PlayerList => {
            let free = state.world.players.values().filter(|p| p.team.is_none()).count();
            vec![format!(
                "{} jugadores · {} agentes libres · ordenados por overall.",
                state.world.players.len(),
                free
            )]
        }
        crate::screen::Screen::PlayerEditor => match state.selected_player.and_then(|id| state.world.player(id)) {
            Some(player) => {
                let team = player
                    .team
                    .map(|t| text::team_name(&state.world, t))
                    .unwrap_or_else(|| "agente libre".into());
                let mut lines = vec![
                    format!(
                        "{} · {} · {} años · {} (overall {})",
                        player.name,
                        player.position.short(),
                        player.age,
                        team,
                        player.overall()
                    ),
                    format!(
                        "Dorsal {} · pie {} · {} cm · {} kg · condición {} · forma {:+}",
                        player.number,
                        crate::editor::foot_options()[crate::editor::foot_index(player.foot)],
                        player.height_cm,
                        player.weight_kg,
                        player.condition,
                        player.form
                    ),
                ];
                lines.extend(attribute_lines(player));
                lines
            }
            None => vec!["No hay jugador seleccionado.".into()],
        },
        crate::screen::Screen::PlayerAttributes => match state
            .selected_player
            .and_then(|id| state.world.player(id))
        {
            Some(player) => vec![format!(
                "{} · {} · overall {}",
                player.name,
                player.position.short(),
                player.overall()
            )],
            None => Vec::new(),
        },
        crate::screen::Screen::CompetitionEditor => vec![format!(
            "{} competiciones · se pueden editar equipos, reglas y formato.",
            state.world.competitions.len()
        )],
        crate::screen::Screen::Settings => vec![
            format!(
                "Resolución {}x{} · cámara {:.1} · dificultad {}",
                state.world.settings.resolution_width,
                state.world.settings.resolution_height,
                state.world.settings.camera_height,
                state.world.settings.difficulty.label()
            ),
            "Pantalla y audio viven en display.json y audio.cfg; el resto se guarda con el mundo."
                .into(),
        ],
        crate::screen::Screen::SaveLoad => vec![
            format!("Directorio: {}", state.save_dir.display()),
            format!("{} partidas encontradas.", state.saves.len()),
        ],
        crate::screen::Screen::Profile => profile_lines(state),
        crate::screen::Screen::TeamPicker | crate::screen::Screen::PlayerPicker => {
            picker_lines(state)
        }
    }
}

/// Detalle del perfil local: estadísticas, medallas por actividad, récords y
/// barras de progreso hacia la próxima medalla.
fn profile_lines(state: &AppState) -> Vec<String> {
    use crate::profile::{
        activity_label, Medal, ACTIVITIES, ACTIVITY_COMPETITION, ACTIVITY_TRAINING,
    };

    let profile = &state.profile;
    let stats = &profile.stats;
    let mut lines = vec![
        format!(
            "Partidos: {} PJ · {} G · {} E · {} P · {} GF · {} GC · diferencia {:+}",
            stats.matches_played,
            stats.matches_won,
            stats.matches_drawn,
            stats.matches_lost,
            stats.goals_for,
            stats.goals_against,
            stats.goal_difference()
        ),
        format!(
            "Victorias {}% · entrenamientos {} · desafíos completados {}",
            stats.win_rate(),
            stats.trainings,
            stats.challenges_completed
        ),
        format!(
            "Medallas: {} oro · {} plata · {} bronce",
            profile.medal_count(Medal::Gold),
            profile.medal_count(Medal::Silver),
            profile.medal_count(Medal::Bronze)
        ),
        format!(
            "Perfil guardado en {}",
            crate::profile::LocalProfile::path(&state.save_dir).display()
        ),
        "MEDALLAS POR ACTIVIDAD".into(),
    ];
    for activity in ACTIVITIES {
        let progress = profile.activity_progress(activity);
        let medal = progress
            .medal
            .map(Medal::label)
            .unwrap_or("sin medalla");
        lines.push(format!(
            "· {}: {}  {}",
            activity_label(activity),
            medal,
            progress.ascii_bar(10)
        ));
    }

    lines.push("RÉCORDS DE ENTRENAMIENTO".into());
    if profile.drill_records.is_empty() {
        lines.push("· Todavía no entrenaste.".into());
    } else {
        for (drill, record) in &profile.drill_records {
            lines.push(format!(
                "· {drill}: mejor {} pts · {} intentos · {}% acierto",
                record.best,
                record.attempts,
                record.accuracy()
            ));
        }
    }
    let progress = profile.activity_progress(ACTIVITY_TRAINING);
    lines.push(format!(
        "  Progreso de entrenamiento: {}",
        progress.ascii_bar(12)
    ));

    lines.push("ACADEMIA".into());
    if profile.academy_records.is_empty() {
        lines.push("· Todavía no jugaste la academia.".into());
    } else {
        for (key, record) in &profile.academy_records {
            lines.push(format!(
                "· {key}: {} pts · {} estrella(s) · medalla {}",
                record.best_score,
                record.best_stars,
                record
                    .medal
                    .map(Medal::label)
                    .unwrap_or("sin medalla")
            ));
        }
    }

    lines.push("ESCENARIOS".into());
    if profile.scenario_records.is_empty() {
        lines.push("· Todavía no jugaste competiciones.".into());
    } else {
        for (scenario, record) in &profile.scenario_records {
            let name: String = if scenario.chars().count() > 22 {
                format!("{}…", scenario.chars().take(21).collect::<String>())
            } else {
                scenario.clone()
            };
            lines.push(format!(
                "· {name}: {}J · {}C · récord {} · {} estrella(s)",
                record.plays, record.completions, record.best_score, record.best_stars
            ));
        }
        let progress = profile.activity_progress(ACTIVITY_COMPETITION);
        lines.push(format!(
            "  Progreso de competiciones: {}",
            progress.ascii_bar(12)
        ));
    }

    lines.push("ESCALERA DE CARRERA".into());
    match profile.ladder() {
        Some(ladder) => {
            lines.push(format!(
                "· {} fecha{} · {} G · {} P · mejor puesto {} · {} título{}",
                ladder.rounds,
                if ladder.rounds == 1 { "" } else { "s" },
                ladder.wins,
                ladder.losses,
                if ladder.best_position == 0 {
                    "-".to_string()
                } else {
                    ladder.best_position.to_string()
                },
                ladder.titles,
                if ladder.titles == 1 { "" } else { "s" }
            ));
        }
        None => lines.push("· Todavía no jugaste una carrera.".into()),
    }

    lines.push("SERIE DE LEYENDA".into());
    match profile.series() {
        Some(series) => lines.push(format!(
            "· {} temporada{} · {} partidos · {} goles · {} título{}",
            series.seasons,
            if series.seasons == 1 { "" } else { "s" },
            series.matches,
            series.goals,
            series.titles,
            if series.titles == 1 { "" } else { "s" }
        )),
        None => lines.push("· Todavía no empezaste una leyenda.".into()),
    }
    lines
}

/// Detalle de los selectores: objetivo, resultados, filtro activo y atajos.
fn picker_lines(state: &AppState) -> Vec<String> {
    let shown = state.picker_result_count();
    let count = if shown == 1 {
        "1 resultado".to_string()
    } else {
        format!("{shown} resultados")
    };
    let mut lines = vec![
        state.pick_target.label().to_string(),
        format!("{count} · {}", state.picker.summary()),
        "Buscá por nombre, ciudad, país o liga: no distingue mayúsculas ni acentos.".into(),
        "Elegí país, después división y por último equipo; las selecciones nacionales van aparte."
            .into(),
    ];
    let branch = state.picker_breadcrumb();
    if !branch.is_empty() {
        lines.push(format!("Rama: {branch}"));
    }
    if shown == 0 && state.picker.is_active() {
        lines.push("⚠ Sin resultados. Limpiá la búsqueda o probá con otro texto.".into());
    }
    lines.push(
        "Atajos: «Buscar» abre el prompt (vacío limpia) · «Orden» rota nombre/liga/país/overall · b vuelve."
            .into(),
    );
    lines
}

fn competition_lines(state: &AppState, id: rb_data::CompetitionId) -> Vec<String> {
    match state.world.competition(id) {
        Some(comp) => {
            vec![
                format!(
                    "{} ({}) · {} · {} · {} equipos",
                    comp.name,
                    comp.short_name,
                    comp.kind.label(),
                    comp.country,
                    comp.teams.len()
                ),
                format!(
                    "Reglas: {} cambios, banco {} · {}{} · puntos {}/{}/{}",
                    comp.rules.substitutions,
                    comp.rules.bench_size,
                    if comp.rules.extra_time {
                        "alargue"
                    } else {
                        "sin alargue"
                    },
                    if comp.rules.penalties {
                        " · penales"
                    } else {
                        ""
                    },
                    comp.rules.points_win,
                    comp.rules.points_draw,
                    comp.rules.points_loss
                ),
                format!(
                "Formato: {} rueda(s) · {} grupo(s) · {} clasificados por grupo · tercer puesto {}",
                comp.format.legs,
                comp.format.group_count,
                comp.format.qualify_per_group,
                if comp.format.third_place_match { "sí" } else { "no" }
            ),
            ]
        }
        None => vec!["Competición inexistente.".into()],
    }
}

fn career_lines(state: &AppState, career: &Career) -> Vec<String> {
    let team = text::team_name(&state.world, career.team);
    let position = career.position(&state.world);
    let table = career.table(&state.world);
    let points = table
        .sorted()
        .iter()
        .find(|e| e.team == career.team)
        .map(|e| e.points)
        .unwrap_or(0);
    let budget = career.budget(&state.world);
    let league = state
        .world
        .competition(career.competition)
        .map(|competition| competition.name.clone())
        .unwrap_or_else(|| "sin liga".into());
    let mut lines = vec![
        format!(
            "{team} · temporada {} · división {}",
            career.season,
            career.division(&state.world)
        ),
        format!("Liga: {league}"),
        format!(
            "Fecha {}/{} · puesto {} · {} puntos · presupuesto {}",
            career.round,
            career.total_rounds(),
            position,
            points,
            budget
        ),
        format!(
            "Reputación {} · plantel {}/{}",
            career.reputation,
            career.squad_size(&state.world),
            career.max_squad(&state.world)
        ),
        format!(
            "Técnico: contrato {} año(s) · sueldo {} · banco del club {}",
            career.manager_years, career.manager_wage, budget
        ),
        format!(
            "Sueldos del plantel: {} · ingresos estimados: {} por temporada",
            career.wage_bill(),
            career.season_income()
        ),
        format!(
            "Mercado: {} · {} ofertas entrantes · saldo financiero {:+}",
            career.transfer_window().label(),
            career.market.pending_offers().len(),
            career.financial_balance(&state.world)
        ),
    ];
    if !career.status.injuries.is_empty() || !career.status.suspensions.is_empty() {
        let unavailable = career.unavailable_players(&state.world);
        lines.push(format!(
            "Bajas ({}): {}",
            unavailable.len(),
            unavailable
                .iter()
                .take(6)
                .map(|(player, reason)| {
                    format!(
                        "{} ({reason})",
                        state
                            .world
                            .player(*player)
                            .map(|p| p.name.clone())
                            .unwrap_or_else(|| format!("#{}", player.0))
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ")
        ));
    }
    for news in career.last_news.iter().take(4) {
        lines.push(format!("Última fecha: {news}"));
    }
    if let Some(intake) = career.last_intake() {
        lines.push(format!(
            "Cantera {}: {} juveniles · {} promovidos (ver «Cantera y desarrollo»)",
            intake.season,
            intake.prospects.len(),
            intake.promoted_count()
        ));
    }
    if !career.last_retirements().is_empty() {
        lines.push(format!(
            "Retiros: {}",
            career
                .last_retirements()
                .iter()
                .map(|record| format!("{} ({})", record.name, record.age))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !career.job_offers.is_empty() {
        lines.push(format!(
            "{} ofertas de trabajo en la pretemporada.",
            career.job_offers.len()
        ));
    }
    if !career.objectives.is_empty() {
        let objectives: Vec<String> = career
            .objectives
            .iter()
            .map(|objective| objective.label())
            .collect();
        lines.push(format!("Objetivos: {}", objectives.join(" · ")));
    }
    if let Some(cup) = career.cup {
        let cup_name = state
            .world
            .competition(cup)
            .map(|competition| competition.name.clone())
            .unwrap_or_else(|| "Copa".into());
        let champion = career
            .cup_champion()
            .map(|team| text::team_name(&state.world, team))
            .unwrap_or_else(|| "en juego".into());
        lines.push(format!("{cup_name}: campeón {champion}"));
    }
    if career.finished {
        lines.push("Temporada terminada: podés iniciar la siguiente.".into());
    }
    if let Some(review) = career.last_review() {
        let met: Vec<String> = review
            .objectives
            .iter()
            .zip(review.met.iter())
            .map(|(objective, met)| {
                format!("{} {}", if *met { "✓" } else { "✗" }, objective.label())
            })
            .collect();
        lines.push(format!(
            "Dirigencia: {} · presupuesto +{} · reputación {:+}",
            if review.all_met() {
                "objetivos cumplidos".to_string()
            } else {
                format!(
                    "{}/{} objetivos",
                    review.met_count(),
                    review.objectives.len()
                )
            },
            review.budget_award,
            review.reputation_change
        ));
        if !met.is_empty() {
            lines.push(met.join(" · "));
        }
    }
    if let Some(summary) = career.last_summary() {
        lines.push(format!(
            "Temporada {}: puesto {} · {} pts · campeón {}",
            summary.season,
            summary.position,
            summary.points,
            text::team_name(&state.world, summary.champion)
        ));
    }
    lines
}

fn attribute_lines(player: &rb_data::Player) -> Vec<String> {
    use crate::editor::ATTRIBUTES;
    ATTRIBUTES
        .chunks(7)
        .map(|chunk| {
            chunk
                .iter()
                .map(|attribute| {
                    format!(
                        "{} {}",
                        attribute.label(),
                        attribute.get(&player.attributes)
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Ser leyenda
// ---------------------------------------------------------------------------

fn legend_setup_lines(state: &AppState) -> Vec<String> {
    let setup = &state.legend_setup;
    let mut lines = vec![
        format!(
            "{} · {} · {} años · {} · dorsal {}",
            setup.name,
            setup.position.short(),
            setup.age,
            setup.nationality,
            setup.number
        ),
        format!("Overall estimado al iniciar: {}", setup.overall()),
    ];
    lines.push(match setup.club.and_then(|club| state.world.team(club)) {
        Some(team) => format!(
            "Club inicial: {} · reputación {}",
            team.name, team.reputation
        ),
        None => "Club inicial: elegí uno para arrancar.".into(),
    });
    lines.push(
        "Los atributos iniciales dependen de la posición y la edad: después crecen con el rendimiento y caen con los años."
            .into(),
    );
    if !state.legend_saves.is_empty() {
        lines.push(format!(
            "{} leyendas guardadas en disco.",
            state.legend_saves.len()
        ));
    }
    lines
}

fn legend_hub_lines(state: &AppState, legend: &crate::legend::LegendCareer) -> Vec<String> {
    let mut lines = vec![
        format!(
            "{} · {} · {} años · overall {}",
            legend.player.name,
            legend.player.position.short(),
            legend.player.age,
            legend.overall()
        ),
        format!(
            "{} · {} · puesto {}/{} · {} puntos",
            legend.club_name(&state.world),
            legend.league_name(&state.world),
            legend.position(&state.world),
            legend.team_count(&state.world),
            legend.points(&state.world)
        ),
        format!(
            "Temporada {} · fecha {}/{} · sueldo {}",
            legend.season,
            legend.round,
            legend.total_rounds(),
            legend.wage
        ),
        format!(
            "Contrato: {} año(s) · banco {} · premios individuales {}",
            legend.contract_years,
            legend.bank,
            legend.award_count()
        ),
        format!("En curso: {}", legend.stats.line()),
    ];
    if let Some(reason) = legend.unavailability() {
        lines.push(format!("Baja: {reason}"));
    }
    if let Some(played) = legend.last_match() {
        lines.push(format!("Último partido: {}", played.summary(&state.world)));
    }
    if let Some(record) = legend.history.last() {
        lines.push(format!("Última temporada: {}", record.summary()));
    }
    if legend.season_finished {
        lines.push("Temporada cerrada: aceptá una oferta o arrancá la siguiente.".into());
        if legend.forced_retirement_next_season() {
            lines.push("⚠ La próxima temporada te retirás por edad.".into());
        }
    }
    lines.push(legend.national.summary());
    if !legend.trophies.is_empty() {
        lines.push(format!(
            "Títulos: {}",
            legend
                .trophies
                .iter()
                .map(|trophy| trophy.name.clone())
                .collect::<Vec<_>>()
                .join(" · ")
        ));
    }
    if legend.retired {
        lines.push("La leyenda se retiró: mirá el resumen en Estadísticas.".into());
    }
    lines
}

fn legend_stats_lines(state: &AppState) -> Vec<String> {
    let Some(legend) = &state.legend else {
        return vec!["No hay leyenda activa.".into()];
    };
    let mut lines = vec![
        legend.player.label(),
        format!(
            "Club: {} · {}",
            legend.club_name(&state.world),
            legend.league_name(&state.world)
        ),
        format!(
            "Contrato {} año(s) · sueldo {} · banco {} · lesionado: {} · sanción: {}",
            legend.contract_years,
            legend.wage,
            legend.bank,
            legend
                .injury
                .map(|injury| injury.label())
                .unwrap_or_else(|| "no".into()),
            legend.suspension
        ),
    ];
    for chunk in crate::editor::ATTRIBUTES.chunks(7) {
        lines.push(
            chunk
                .iter()
                .map(|attribute| {
                    format!(
                        "{} {}",
                        attribute.label(),
                        attribute.get(&legend.player.attributes)
                    )
                })
                .collect::<Vec<_>>()
                .join(" · "),
        );
    }
    lines.push(format!("Carrera: {}", legend.career_stats().line()));
    lines.push(format!("En curso: {}", legend.stats.line()));
    lines.push(legend.national.summary());
    for callup in legend.national.callups.iter().rev().take(5) {
        lines.push(format!("· Selección {}", callup.label()));
    }
    for record in legend.history.iter().rev().take(8) {
        lines.push(format!("· {}", record.summary()));
        if !record.awards.names().is_empty() {
            lines.push(format!("   premios: {}", record.awards.summary()));
        }
    }
    let records = legend.records();
    lines.push(format!(
        "Récords: {} goles de carrera · mejor temporada {} goles (T{}) · {} títulos · {} premios",
        records.career_goals,
        records
            .most_goals_season
            .map(|(_, goals)| goals)
            .unwrap_or(0),
        records
            .most_goals_season
            .map(|(season, _)| season)
            .unwrap_or(0),
        records.titles,
        records.awards
    ));
    lines.extend(legend.palmares_lines(&state.world));
    if !legend.trophies.is_empty() {
        lines.push("Títulos:".into());
        for trophy in &legend.trophies {
            lines.push(format!(
                "· T{} · {} · {}",
                trophy.season,
                text::team_name(&state.world, trophy.club),
                trophy.name
            ));
        }
    }
    if let Some(summary) = &legend.summary {
        lines.push("Resumen de retiro:".into());
        lines.push(format!(
            "{} · {} · {} temporadas",
            summary.name,
            summary.position.short(),
            summary.seasons
        ));
        lines.push(summary.stats.line());
        lines.push(format!(
            "Mejor overall {} · {} títulos · {} clubes",
            summary.best_overall,
            summary.titles(),
            summary.clubs.len()
        ));
        lines.push(format!(
            "Selección: {} partidos · {} goles",
            summary.national_caps, summary.national_goals
        ));
        lines.push(format!(
            "Clubes: {}",
            summary
                .clubs
                .iter()
                .map(|club| text::team_name(&state.world, *club))
                .collect::<Vec<_>>()
                .join(" · ")
        ));
    }
    lines
}

fn legend_market_lines(state: &AppState) -> Vec<String> {
    let Some(legend) = &state.legend else {
        return vec!["No hay leyenda activa.".into()];
    };
    let mut lines = vec![
        format!(
            "{} · overall {} · {} años",
            legend.player.name,
            legend.overall(),
            legend.player.age
        ),
        format!(
            "Club actual: {} · sueldo {} · contrato {} año(s)",
            legend.club_name(&state.world),
            legend.wage,
            legend.contract_years
        ),
    ];
    if !legend.season_finished {
        lines.push("El mercado se abre cuando termina la temporada.".into());
        return lines;
    }
    if legend.retired {
        lines.push("La leyenda está retirada: no hay mercado.".into());
        return lines;
    }
    if legend.offers.is_empty() {
        lines.push("No hay ofertas: podés quedarte en tu club.".into());
    } else {
        lines.push(format!(
            "{} ofertas para la próxima temporada:",
            legend.offers.len()
        ));
        for (index, offer) in legend.offers.iter().enumerate() {
            let tag = if offer.club == legend.club {
                " · renovación"
            } else {
                ""
            };
            lines.push(format!(
                "{}. {}{}",
                index + 1,
                offer.label(&state.world),
                tag
            ));
        }
    }
    lines
}
