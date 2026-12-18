//! Escenarios de práctica: catálogo, detalle y código compartible.
//!
//! Un escenario es un partido que arranca en un minuto y marcador a medida con
//! un objetivo a cumplir (`rb-sim` aporta [`ScenarioSpec`], [`ScenarioGoal`] y
//! la evaluación con estrellas). Esta capa guarda el catálogo inicial de
//! desafíos, la selección y el código corto que se puede mostrar o pegar para
//! compartir un escenario.
//!
//! Es lógica pura: [`ScenarioBrowser`] mantiene el cursor y el escenario
//! pegado; la pantalla muestra [`ScenarioCard`] y los helpers de texto.

use rb_data::{Difficulty, TeamId, World};
use rb_sim::{
    MatchConfig, MatchEngine, ScenarioCodeError, ScenarioGoal, ScenarioOutcome, ScenarioSpec,
};

/// Catálogo inicial de escenarios: 10 desafíos variados.
pub const SCENARIO_CATALOG: [ScenarioEntry; 10] = [
    ScenarioEntry {
        id: "remontada-clasica",
        name: "Remontada clásica",
        description: "Perdiendo 0-2 a los 70': dalo vuelta.",
        objective: ScenarioGoal::Remontar,
        difficulty: Difficulty::Professional,
        minute: 70,
        score: (0, 2),
        possession: 45,
        seed: 11,
    },
    ScenarioEntry {
        id: "remontada-al-limite",
        name: "Remontada al límite",
        description: "1-3 a los 80': remontá antes del minuto 90.",
        objective: ScenarioGoal::RemontarEnMinutos,
        difficulty: Difficulty::TopPlayer,
        minute: 80,
        score: (1, 3),
        possession: 48,
        seed: 12,
    },
    ScenarioEntry {
        id: "ganar-por-dos",
        name: "Ganar por dos",
        description: "Partido desde cero: ganá por dos goles o más.",
        objective: ScenarioGoal::GanarPorDos,
        difficulty: Difficulty::Regular,
        minute: 0,
        score: (0, 0),
        possession: 50,
        seed: 13,
    },
    ScenarioEntry {
        id: "arco-en-cero",
        name: "Arco en cero",
        description: "A los 55' y 0-0: no te conviertan.",
        objective: ScenarioGoal::MantenerArcoEnCero,
        difficulty: Difficulty::Professional,
        minute: 55,
        score: (0, 0),
        possession: 55,
        seed: 14,
    },
    ScenarioEntry {
        id: "gol-de-jugador",
        name: "Gol de un jugador",
        description: "Que convierta un jugador de campo, no en contra.",
        objective: ScenarioGoal::MarcarConJugador,
        difficulty: Difficulty::Amateur,
        minute: 0,
        score: (0, 0),
        possession: 50,
        seed: 15,
    },
    ScenarioEntry {
        id: "diez-minutos",
        name: "Diez minutos, un gol",
        description: "Entrás a los 80': marcá y ganá antes del final.",
        objective: ScenarioGoal::Ganar,
        difficulty: Difficulty::Professional,
        minute: 80,
        score: (0, 0),
        possession: 52,
        seed: 16,
    },
    ScenarioEntry {
        id: "defender-la-minima",
        name: "Defender la mínima",
        description: "Ganás 1-0 a los 60': aguantá y quedate con el partido.",
        objective: ScenarioGoal::Ganar,
        difficulty: Difficulty::TopPlayer,
        minute: 60,
        score: (1, 0),
        possession: 40,
        seed: 17,
    },
    ScenarioEntry {
        id: "contra-corriente",
        name: "Contra corriente",
        description: "Arranca el segundo tiempo 0-1: dale vuelta.",
        objective: ScenarioGoal::Remontar,
        difficulty: Difficulty::Superstar,
        minute: 45,
        score: (0, 1),
        possession: 47,
        seed: 18,
    },
    ScenarioEntry {
        id: "cerrar-el-partido",
        name: "Cerrar el partido",
        description: "1-0 a los 75': mantené el arco en cero.",
        objective: ScenarioGoal::MantenerArcoEnCero,
        difficulty: Difficulty::Professional,
        minute: 75,
        score: (1, 0),
        possession: 51,
        seed: 19,
    },
    ScenarioEntry {
        id: "ultimo-aliento",
        name: "Último aliento",
        description: "1-1 a los 88': un gol y se gana.",
        objective: ScenarioGoal::Ganar,
        difficulty: Difficulty::TopPlayer,
        minute: 88,
        score: (1, 1),
        possession: 50,
        seed: 20,
    },
];

/// Entrada del catálogo de escenarios.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScenarioEntry {
    /// Identificador estable (clave del récord en el perfil).
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub objective: ScenarioGoal,
    pub difficulty: Difficulty,
    /// Minuto de inicio.
    pub minute: u16,
    /// Marcador inicial (local, visitante).
    pub score: (u8, u8),
    /// Posesión inicial del local, en porcentaje.
    pub possession: u8,
    /// Semilla del partido (determinista y reproducible).
    pub seed: u64,
}

impl ScenarioEntry {
    /// Especificación completa del escenario.
    pub fn spec(&self) -> ScenarioSpec {
        ScenarioSpec {
            minute: self.minute,
            score: self.score,
            possession: self.possession,
            objective: self.objective,
            difficulty: self.difficulty,
            seed: self.seed,
            ..Default::default()
        }
    }

    /// Tarjeta lista para mostrar y elegir.
    pub fn card(&self) -> ScenarioCard {
        ScenarioCard {
            id: self.id.to_string(),
            name: self.name.to_string(),
            description: self.description.to_string(),
            spec: self.spec(),
            custom: false,
        }
    }
}

/// Escenario mostrable: del catálogo o pegado como código.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioCard {
    pub id: String,
    pub name: String,
    pub description: String,
    pub spec: ScenarioSpec,
    /// Vino de un código compartido pegado por el usuario.
    pub custom: bool,
}

impl ScenarioCard {
    /// Código compartible del escenario.
    pub fn share_code(&self) -> String {
        self.spec.share_code()
    }

    /// Criterios de estrellas del objetivo.
    pub fn star_criteria(&self) -> [&'static str; 3] {
        star_criteria(self.spec.objective)
    }

    /// Líneas del detalle: identidad, estado inicial y estrellas.
    pub fn detail_lines(&self) -> Vec<String> {
        let mut lines = vec![
            self.description.clone(),
            format!(
                "Objetivo: {} · dificultad {}",
                self.spec.objective.label(),
                self.spec.difficulty.label()
            ),
            format!(
                "Arranca en el minuto {} · marcador {}-{} · posesión {}%",
                self.spec.minute_clamped(),
                self.spec.score.0,
                self.spec.score.1,
                self.spec.possession_clamped()
            ),
            format!("Código compartible: {}", self.share_code()),
            "Estrellas:".to_string(),
        ];
        for criterion in self.star_criteria() {
            lines.push(format!("· {criterion}"));
        }
        lines
    }
}

/// Criterios de estrellas de un objetivo: no cumplido, cumplido y con bonus.
///
/// Refleja exactamente lo que evalúa [`rb_sim::evaluate_scenario`].
pub fn star_criteria(goal: ScenarioGoal) -> [&'static str; 3] {
    [
        "1 estrella: el objetivo no se cumple",
        "2 estrellas: cumplí el objetivo",
        match goal {
            ScenarioGoal::Ganar => "3 estrellas: ganar por dos o más, o con el arco en cero",
            ScenarioGoal::GanarPorDos => "3 estrellas: ganar por tres o más",
            ScenarioGoal::MantenerArcoEnCero => "3 estrellas: mantener el cero y además ganar",
            ScenarioGoal::Remontar | ScenarioGoal::RemontarEnMinutos => {
                "3 estrellas: dar vuelta por dos o más"
            }
            ScenarioGoal::MarcarConJugador => "3 estrellas: con el arco en cero o por dos o más",
        },
    ]
}

/// Estado de la pantalla de escenarios: cursor, escenario pegado y error del
/// último código rechazado.
#[derive(Debug, Clone)]
pub struct ScenarioBrowser {
    pub cursor: usize,
    catalog: Vec<ScenarioCard>,
    /// Escenario aceptado desde un código pegado (si hay).
    pub custom: Option<ScenarioCard>,
    /// Último código pegado, tal como se ingresó.
    pub last_code: Option<String>,
    /// Error del último código inválido (el escenario no cambia).
    pub code_error: Option<String>,
}

impl Default for ScenarioBrowser {
    fn default() -> Self {
        Self::new()
    }
}

impl ScenarioBrowser {
    pub fn new() -> Self {
        Self {
            cursor: 0,
            catalog: SCENARIO_CATALOG.iter().map(ScenarioEntry::card).collect(),
            custom: None,
            last_code: None,
            code_error: None,
        }
    }

    /// Escenarios del catálogo (sin el pegado).
    pub fn catalog(&self) -> &[ScenarioCard] {
        &self.catalog
    }

    /// Todas las tarjetas: catálogo y, al final, el escenario pegado.
    pub fn cards(&self) -> Vec<&ScenarioCard> {
        let mut cards: Vec<&ScenarioCard> = self.catalog.iter().collect();
        if let Some(custom) = &self.custom {
            cards.push(custom);
        }
        cards
    }

    pub fn len(&self) -> usize {
        self.catalog.len() + usize::from(self.custom.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn card_at(&self, index: usize) -> Option<&ScenarioCard> {
        if index < self.catalog.len() {
            self.catalog.get(index)
        } else {
            self.custom.as_ref()
        }
    }

    /// Tarjeta bajo el cursor.
    pub fn selected(&self) -> Option<&ScenarioCard> {
        self.card_at(self.cursor)
    }

    /// Mueve el cursor con vuelta.
    pub fn step_cursor(&mut self, delta: isize) {
        let len = self.len();
        if len == 0 {
            self.cursor = 0;
            return;
        }
        self.cursor = (self.cursor as isize + delta).rem_euclid(len as isize) as usize;
    }

    pub fn cursor_up(&mut self) {
        self.step_cursor(-1);
    }

    pub fn cursor_down(&mut self) {
        self.step_cursor(1);
    }

    /// Coloca el cursor si el índice existe.
    pub fn set_cursor(&mut self, index: usize) {
        if index < self.len() {
            self.cursor = index;
        }
    }

    /// Acepta un código pegado.
    ///
    /// Un código válido agrega (o reemplaza) el escenario pegado al final del
    /// catálogo y deja el cursor encima. Un código inválido se rechaza sin
    /// tocar la selección: solo queda el error para mostrar.
    pub fn accept_code(&mut self, code: &str) -> Result<ScenarioCard, ScenarioCodeError> {
        match ScenarioSpec::decode(code) {
            Ok(spec) => {
                let card = ScenarioCard {
                    id: format!("codigo-{}", spec.share_code()),
                    name: format!("Código {}", spec.share_code()),
                    description: format!("Escenario compartido: {}.", spec.objective.label()),
                    spec,
                    custom: true,
                };
                self.custom = Some(card.clone());
                self.cursor = self.len() - 1;
                self.last_code = Some(code.trim().to_ascii_uppercase());
                self.code_error = None;
                Ok(card)
            }
            Err(error) => {
                self.code_error = Some(error.to_string());
                Err(error)
            }
        }
    }

    /// Arma el partido del escenario seleccionado para `home`/`away`.
    pub fn build_match(
        &self,
        world: &World,
        home: TeamId,
        away: TeamId,
    ) -> Result<ScenarioMatch, String> {
        let card = self.selected().ok_or("no hay escenario elegido")?;
        let spec = &card.spec;
        let setup = MatchConfig::friendly(world, home, away, spec.seed)
            .with_modifiers(spec.modifiers.clone());
        let engine = MatchEngine::from_scenario(world, home, away, spec, setup);
        Ok(ScenarioMatch::new(card.id.clone(), spec.clone(), engine))
    }
}

/// Partido de un escenario en curso: motor, especificación y tarjeta de origen.
///
/// `rb_sim::MatchEngine` no implementa `Debug`, así que este envoltorio lo
/// resume (minuto y marcador) y viaja dentro de [`crate::screen::AppState`].
pub struct ScenarioMatch {
    card_id: String,
    spec: ScenarioSpec,
    engine: MatchEngine,
}

impl ScenarioMatch {
    pub fn new(card_id: impl Into<String>, spec: ScenarioSpec, engine: MatchEngine) -> Self {
        Self {
            card_id: card_id.into(),
            spec,
            engine,
        }
    }

    /// Id de la tarjeta que originó el partido (clave del récord).
    pub fn card_id(&self) -> &str {
        &self.card_id
    }

    pub fn spec(&self) -> &ScenarioSpec {
        &self.spec
    }

    pub fn engine(&self) -> &MatchEngine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut MatchEngine {
        &mut self.engine
    }

    /// Corre el partido hasta el final.
    pub fn simulate_to_end(&mut self) {
        self.engine.simulate_to_end();
    }

    /// Evalúa el resultado contra el objetivo: estrellas y marcador final.
    pub fn evaluate(&self) -> ScenarioOutcome {
        rb_sim::evaluate_scenario(&self.engine, &self.spec)
    }
}

impl std::fmt::Debug for ScenarioMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScenarioMatch")
            .field("card_id", &self.card_id)
            .field("minute", &self.engine.minute())
            .field(
                "score",
                &(self.engine.teams[0].score, self.engine.teams[1].score),
            )
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world_and_teams() -> (World, TeamId, TeamId) {
        let world = World::sample();
        let mut teams: Vec<TeamId> = world.teams.keys().copied().collect();
        teams.sort();
        (world, teams[0], teams[1])
    }

    #[test]
    fn catalog_is_sized_unique_and_playable() {
        let browser = ScenarioBrowser::new();
        let cards = browser.cards();
        assert!(
            (8..=12).contains(&cards.len()),
            "catálogo inicial de 8 a 12: {}",
            cards.len()
        );
        let mut ids: Vec<&str> = cards.iter().map(|card| card.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), cards.len(), "ids únicos");
        let mut names: Vec<&str> = cards.iter().map(|card| card.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), cards.len(), "nombres únicos");
        for card in &cards {
            assert!(!card.description.is_empty());
            assert!(!card.share_code().is_empty());
            // Los escenarios de remontada arrancan perdiendo.
            if matches!(
                card.spec.objective,
                ScenarioGoal::Remontar | ScenarioGoal::RemontarEnMinutos
            ) {
                assert!(
                    card.spec.score.0 < card.spec.score.1,
                    "{} debería arrancar perdiendo",
                    card.name
                );
            }
            assert_eq!(card.star_criteria().len(), 3);
        }
    }

    #[test]
    fn cursor_wraps_and_clamps() {
        let mut browser = ScenarioBrowser::new();
        let len = browser.len();
        browser.cursor_up();
        assert_eq!(browser.cursor, len - 1);
        browser.cursor_down();
        assert_eq!(browser.cursor, 0);
        browser.set_cursor(len + 3);
        assert_eq!(browser.cursor, 0, "un índice inválido no mueve el cursor");
        browser.set_cursor(4);
        assert_eq!(browser.selected().unwrap(), &browser.catalog()[4]);
    }

    #[test]
    fn accepting_a_valid_code_adds_a_custom_scenario() {
        let mut browser = ScenarioBrowser::new();
        let spec = ScenarioSpec::new(ScenarioGoal::GanarPorDos, Difficulty::TopPlayer, 0x1234);
        let code = spec.share_code();
        let card = browser.accept_code(&code).unwrap();
        assert!(card.custom);
        assert_eq!(browser.len(), browser.catalog().len() + 1);
        assert_eq!(browser.selected().unwrap(), &card);
        assert_eq!(browser.last_code.as_deref(), Some(code.as_str()));
        assert!(browser.code_error.is_none());
        assert_eq!(card.spec.objective, ScenarioGoal::GanarPorDos);
        assert_eq!(card.spec.difficulty, Difficulty::TopPlayer);
        assert_eq!(card.spec.seed, 0x1234);
        // Pegar otro código reemplaza al anterior (no se acumulan).
        browser
            .accept_code(
                &ScenarioSpec::new(ScenarioGoal::MantenerArcoEnCero, Difficulty::Amateur, 5)
                    .share_code(),
            )
            .unwrap();
        assert_eq!(browser.len(), browser.catalog().len() + 1);
        assert_eq!(
            browser.selected().unwrap().spec.objective,
            ScenarioGoal::MantenerArcoEnCero
        );
    }

    #[test]
    fn invalid_codes_are_rejected_without_changing_the_selection() {
        let mut browser = ScenarioBrowser::new();
        browser.set_cursor(2);
        let before = browser.selected().cloned();
        for code in [
            "",
            "no-es-un-codigo",
            "RB1-WIN-Z-1-00",
            "RB1-WIN-P-1-00", // control inválido
        ] {
            let error = browser.accept_code(code).unwrap_err();
            assert!(!error.to_string().is_empty());
            assert!(
                browser.code_error.is_some(),
                "queda el error para mostrar ({code:?})"
            );
            assert!(
                browser.custom.is_none(),
                "no se agrega el escenario ({code:?})"
            );
            assert_eq!(
                browser.selected().cloned(),
                before,
                "la selección no cambia"
            );
        }
        // Un código válido posterior limpia el error.
        let code = ScenarioSpec::new(ScenarioGoal::Ganar, Difficulty::Regular, 9).share_code();
        browser.accept_code(&code).unwrap();
        assert!(browser.code_error.is_none());
    }

    #[test]
    fn building_a_match_uses_the_scenario_configuration() {
        let (world, home, away) = world_and_teams();
        let browser = ScenarioBrowser::new();
        let card = browser.catalog()[0].clone();
        let scenario = browser.build_match(&world, home, away).unwrap();
        assert_eq!(scenario.card_id(), card.id);
        assert_eq!(scenario.spec(), &card.spec);
        let engine = scenario.engine();
        assert!((engine.minute() - card.spec.minute as f32).abs() < 0.01);
        assert_eq!(engine.teams[0].score, card.spec.score.0);
        assert_eq!(engine.teams[1].score, card.spec.score.1);
        assert_eq!(engine.difficulty(), card.spec.difficulty);
        assert_eq!(engine.modifiers(), &card.spec.modifiers);
        assert_eq!(engine.config.seed, card.spec.seed);
    }

    #[test]
    fn evaluating_reports_stars_for_the_selected_card() {
        let (world, home, away) = world_and_teams();
        let mut browser = ScenarioBrowser::new();
        // «Ganar por dos» arranca 0-0: forzamos un 3-0 en el motor.
        let index = browser
            .catalog()
            .iter()
            .position(|card| card.spec.objective == ScenarioGoal::GanarPorDos)
            .unwrap();
        browser.set_cursor(index);
        let mut scenario = browser.build_match(&world, home, away).unwrap();
        scenario.engine_mut().teams[0].score = 3;
        scenario.engine_mut().teams[1].score = 0;
        let outcome = scenario.evaluate();
        assert!(outcome.achieved);
        assert_eq!(outcome.stars, 3);
    }

    #[test]
    fn every_goal_has_three_star_criteria() {
        for goal in ScenarioGoal::ALL {
            let criteria = star_criteria(goal);
            assert!(criteria[0].starts_with("1 estrella"));
            assert!(criteria[1].starts_with("2 estrellas"));
            assert!(criteria[2].starts_with("3 estrellas"));
        }
    }
}
