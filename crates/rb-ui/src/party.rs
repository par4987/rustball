//! Reglas «party» del amistoso: serie, sorteo de equipos y reglas de casa.
//!
//! [`PartyRules`] junta las opciones que se eligen antes de jugar (mejor de
//! 1/3/5/7, equipos al azar, sin offside, sin faltas, primero a N goles, gol de
//! oro y preset de balón) y las traduce a [`MatchModifiers`] para el motor de
//! `rb-sim`. [`PartyState`] lleva además la serie en curso con
//! [`SeriesState`] de `rb-comp`: cada partido suma una victoria y la serie
//! termina cuando un lado llega a las victorias necesarias.
//!
//! Es lógica pura: no dibuja ni lee entradas.

use rb_comp::{SeriesSide, SeriesSpec, SeriesState};
use rb_core::rng::Rng;
use rb_data::{TeamId, World};
use rb_sim::{BallPreset, MatchModifiers, WinCondition};

/// Formatos de serie ofrecidos (siempre impar).
pub const SERIES_FORMATS: [u8; 4] = [1, 3, 5, 7];

/// Objetivos «primero a N goles» ofrecidos (`None` = tiempo completo).
pub const FIRST_TO_OPTIONS: [Option<u8>; 5] = [None, Some(1), Some(2), Some(3), Some(5)];

/// Regla configurable del modo party.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PartyRule {
    Series,
    RandomTeams,
    Offside,
    Fouls,
    Cards,
    ThrowIns,
    FirstTo,
    GoldenGoal,
    Ball,
}

impl PartyRule {
    /// Reglas en el orden en que se muestran.
    pub const ALL: [PartyRule; 9] = [
        PartyRule::Series,
        PartyRule::RandomTeams,
        PartyRule::Offside,
        PartyRule::Fouls,
        PartyRule::Cards,
        PartyRule::ThrowIns,
        PartyRule::FirstTo,
        PartyRule::GoldenGoal,
        PartyRule::Ball,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PartyRule::Series => "Formato de serie",
            PartyRule::RandomTeams => "Equipos al azar",
            PartyRule::Offside => "Offside",
            PartyRule::Fouls => "Faltas",
            PartyRule::Cards => "Tarjetas",
            PartyRule::ThrowIns => "Laterales con las manos",
            PartyRule::FirstTo => "Primero a",
            PartyRule::GoldenGoal => "Gol de oro",
            PartyRule::Ball => "Balón",
        }
    }

    /// Ayuda breve de la regla.
    pub fn hint(self) -> &'static str {
        match self {
            PartyRule::Series => "mejor de 1, 3, 5 o 7 partidos",
            PartyRule::RandomTeams => "sortea local y visitante al jugar",
            PartyRule::Offside => "apagado no se cobra la Ley 11",
            PartyRule::Fouls => "apagado no se cobran faltas",
            PartyRule::Cards => "apagado no hay amarillas ni rojas",
            PartyRule::ThrowIns => "apagado la banda se repone a pie",
            PartyRule::FirstTo => "el partido termina al llegar a N goles",
            PartyRule::GoldenGoal => "en el alargue define el primer gol",
            PartyRule::Ball => "física del balón: normal, resbaloso, liviana o pesada",
        }
    }
}

/// Opciones party del amistoso.
#[derive(Debug, Clone, PartialEq)]
pub struct PartyRules {
    /// Partidos máximos de la serie (1 = partido único).
    pub best_of: u8,
    /// Sortear los equipos al empezar.
    pub random_teams: bool,
    pub offside: bool,
    pub fouls: bool,
    pub cards: bool,
    pub throw_ins: bool,
    /// Termina al llegar a N goles (`None` = tiempo completo).
    pub first_to: Option<u8>,
    /// Gol de oro en el alargue.
    pub golden_goal: bool,
    /// Preset de física del balón.
    pub ball: BallPreset,
}

impl Default for PartyRules {
    fn default() -> Self {
        Self {
            best_of: 1,
            random_teams: false,
            offside: true,
            fouls: true,
            cards: true,
            throw_ins: true,
            first_to: None,
            golden_goal: false,
            ball: BallPreset::Normal,
        }
    }
}

impl PartyRules {
    pub fn new() -> Self {
        Self::default()
    }

    /// ¿Se juega una serie de varios partidos?
    pub fn series_active(&self) -> bool {
        self.best_of > 1
    }

    /// Texto del formato de serie.
    pub fn series_label(&self) -> String {
        if self.best_of <= 1 {
            "Partido único".to_string()
        } else {
            format!("Al mejor de {}", self.best_of)
        }
    }

    /// Condición de finalización del partido.
    pub fn win_condition(&self) -> WinCondition {
        if self.golden_goal {
            WinCondition::GoldenGoal
        } else {
            match self.first_to {
                Some(goals) => WinCondition::FirstTo(goals),
                None => WinCondition::FullTime,
            }
        }
    }

    /// Traduce las reglas de casa a los modificadores del motor.
    pub fn modifiers(&self) -> MatchModifiers {
        let mut modifiers = MatchModifiers::default()
            .with_offside(self.offside)
            .with_fouls(self.fouls)
            .with_cards(self.cards)
            .with_throw_ins(self.throw_ins)
            .with_win_condition(self.win_condition());
        if self.ball != BallPreset::Normal {
            modifiers = modifiers.with_ball_preset(self.ball);
        }
        modifiers
    }

    /// Rota el valor de una regla (tecla derecha / enter / clic).
    pub fn cycle(&mut self, rule: PartyRule) {
        match rule {
            PartyRule::Series => {
                let index = SERIES_FORMATS
                    .iter()
                    .position(|format| *format == self.best_of)
                    .unwrap_or(0);
                self.best_of = SERIES_FORMATS[(index + 1) % SERIES_FORMATS.len()];
            }
            PartyRule::RandomTeams => self.random_teams = !self.random_teams,
            PartyRule::Offside => self.offside = !self.offside,
            PartyRule::Fouls => self.fouls = !self.fouls,
            PartyRule::Cards => self.cards = !self.cards,
            PartyRule::ThrowIns => self.throw_ins = !self.throw_ins,
            PartyRule::FirstTo => {
                let index = FIRST_TO_OPTIONS
                    .iter()
                    .position(|option| *option == self.first_to)
                    .unwrap_or(0);
                self.first_to = FIRST_TO_OPTIONS[(index + 1) % FIRST_TO_OPTIONS.len()];
                if self.first_to.is_some() {
                    self.golden_goal = false;
                }
            }
            PartyRule::GoldenGoal => {
                self.golden_goal = !self.golden_goal;
                if self.golden_goal {
                    self.first_to = None;
                }
            }
            PartyRule::Ball => {
                let index = BallPreset::ALL
                    .iter()
                    .position(|preset| *preset == self.ball)
                    .unwrap_or(0);
                self.ball = BallPreset::ALL[(index + 1) % BallPreset::ALL.len()];
            }
        }
    }

    /// Texto del valor actual de la regla.
    pub fn value(&self, rule: PartyRule) -> String {
        match rule {
            PartyRule::Series => self.series_label(),
            PartyRule::RandomTeams => yes_no(self.random_teams),
            PartyRule::Offside => yes_no(self.offside),
            PartyRule::Fouls => yes_no(self.fouls),
            PartyRule::Cards => yes_no(self.cards),
            PartyRule::ThrowIns => yes_no(self.throw_ins),
            PartyRule::FirstTo => match self.first_to {
                Some(goals) => format!("Primero a {goals}"),
                None => "Tiempo completo".to_string(),
            },
            PartyRule::GoldenGoal => yes_no(self.golden_goal),
            PartyRule::Ball => self.ball.label().to_string(),
        }
    }

    /// Reglas de casa activas, listas para mostrar.
    pub fn house_rules(&self) -> Vec<String> {
        let mut rules = Vec::new();
        if !self.offside {
            rules.push("Sin offside".to_string());
        }
        if !self.fouls {
            rules.push("Sin faltas".to_string());
        }
        if !self.cards {
            rules.push("Sin tarjetas".to_string());
        }
        if !self.throw_ins {
            rules.push("Laterales a pie".to_string());
        }
        match self.win_condition() {
            WinCondition::FullTime => {}
            WinCondition::FirstTo(goals) => rules.push(format!("Primero a {goals}")),
            WinCondition::GoldenGoal => rules.push("Gol de oro".to_string()),
        }
        if self.ball != BallPreset::Normal {
            rules.push(format!("Balón {}", self.ball.name()));
        }
        rules
    }

    /// Resumen corto de las reglas de casa.
    pub fn house_summary(&self) -> String {
        let rules = self.house_rules();
        if rules.is_empty() {
            "Reglas estándar".to_string()
        } else {
            rules.join(" · ")
        }
    }

    /// Sortea dos equipos distintos del mundo, de forma determinista.
    pub fn random_teams(&self, world: &World, seed: u64) -> Option<(TeamId, TeamId)> {
        random_teams(world, seed)
    }
}

/// Sortea dos equipos distintos con una semilla: mismo seed, mismo sorteo.
pub fn random_teams(world: &World, seed: u64) -> Option<(TeamId, TeamId)> {
    let mut teams: Vec<TeamId> = world.teams.keys().copied().collect();
    if teams.len() < 2 {
        return None;
    }
    let mut rng = Rng::new(seed);
    rng.shuffle(&mut teams);
    Some((teams[0], teams[1]))
}

/// Un partido jugado dentro de la serie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyGame {
    pub home_goals: u8,
    pub away_goals: u8,
    /// Lado que se llevó el partido.
    pub winner: SeriesSide,
}

/// Resultado de registrar un partido en la serie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyUpdate {
    pub winner: SeriesSide,
    pub wins_home: u8,
    pub wins_away: u8,
    /// Victorias necesarias para ganar la serie.
    pub needed: u8,
    /// La serie terminó con este partido.
    pub finished: bool,
    /// Equipo campeón de la serie, si terminó.
    pub champion: Option<TeamId>,
}

impl PartyUpdate {
    /// Línea de estado para la pantalla de resultado.
    pub fn line(&self, world: &World, home_team: TeamId, away_team: TeamId) -> String {
        match self.champion {
            Some(champion) => format!(
                "¡Serie terminada! {} gana {}-{} y se lleva la serie.",
                crate::text::team_name(world, champion),
                self.wins_home,
                self.wins_away
            ),
            None => {
                let winner_name = match self.winner {
                    SeriesSide::Home => crate::text::team_name(world, home_team),
                    SeriesSide::Away => crate::text::team_name(world, away_team),
                };
                format!(
                    "Serie {} - {} · al mejor de {} · ganó {}",
                    self.wins_home,
                    self.wins_away,
                    self.needed * 2 - 1,
                    winner_name
                )
            }
        }
    }
}

/// Estado party del amistoso: reglas y serie en curso.
#[derive(Debug, Clone, Default)]
pub struct PartyState {
    pub rules: PartyRules,
    pub series: Option<SeriesState>,
    pub last_game: Option<PartyGame>,
}

impl PartyState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Prepara la serie para `home`/`away` si hace falta (equipos, formato o
    /// serie terminada). Devuelve `true` si arrancó una serie nueva.
    pub fn ensure_series(&mut self, home: TeamId, away: TeamId, seed: u64) -> Result<bool, String> {
        if !self.rules.series_active() {
            self.series = None;
            return Ok(false);
        }
        let needs_new = match &self.series {
            Some(series) => {
                series.spec.home != home
                    || series.spec.away != away
                    || series.spec.best_of != self.rules.best_of
                    || series.is_finished()
            }
            None => true,
        };
        if needs_new {
            self.series = Some(SeriesState::new(
                SeriesSpec::new(self.rules.best_of, home, away),
                seed,
            )?);
            self.last_game = None;
        }
        Ok(needs_new)
    }

    /// Registra el marcador del último partido en la serie.
    ///
    /// Un empate no define ganador y la serie lo rechaza: el estado no cambia.
    pub fn record_result(&mut self, home_goals: u8, away_goals: u8) -> Result<PartyUpdate, String> {
        let series = self.series.as_mut().ok_or("no hay serie activa")?;
        let winner = series.record_score(home_goals, away_goals)?;
        self.last_game = Some(PartyGame {
            home_goals,
            away_goals,
            winner,
        });
        Ok(PartyUpdate {
            winner,
            wins_home: series.wins_home,
            wins_away: series.wins_away,
            needed: series.wins_needed(),
            finished: series.is_finished(),
            champion: series.winner(),
        })
    }

    /// Línea de estado de la serie (o `None` si no hay serie).
    pub fn score_line(&self) -> Option<String> {
        let series = self.series.as_ref()?;
        if series.is_finished() {
            Some(format!(
                "Serie al mejor de {}: {} - {} · terminada",
                series.spec.best_of, series.wins_home, series.wins_away
            ))
        } else {
            Some(format!(
                "Serie al mejor de {}: {} - {} · próximos: {}",
                series.spec.best_of,
                series.wins_home,
                series.wins_away,
                series.games_played + 1
            ))
        }
    }

    /// Ganador de la serie, si terminó.
    pub fn champion(&self) -> Option<TeamId> {
        self.series.as_ref().and_then(SeriesState::winner)
    }

    /// Describe la serie para el resumen del partido.
    pub fn summary(&self, world: &World) -> Option<String> {
        let series = self.series.as_ref()?;
        Some(format!(
            "Serie {} - {} (al mejor de {}){}",
            series.wins_home,
            series.wins_away,
            series.spec.best_of,
            series
                .winner()
                .map(|team| format!(" · campeón: {}", crate::text::team_name(world, team)))
                .unwrap_or_default()
        ))
    }

    /// Reinicia la serie conservando equipos y reglas.
    pub fn reset_series(&mut self) {
        if let Some(series) = &mut self.series {
            series.reset();
        }
        self.last_game = None;
    }

    /// Baja la serie y la deja empezar de nuevo en el próximo partido.
    pub fn clear_series(&mut self) {
        self.series = None;
        self.last_game = None;
    }
}

fn yes_no(value: bool) -> String {
    if value {
        "Sí".to_string()
    } else {
        "No".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        World::sample()
    }

    #[test]
    fn defaults_keep_standard_rules() {
        let rules = PartyRules::new();
        assert_eq!(rules.best_of, 1);
        assert!(!rules.series_active());
        assert_eq!(rules.modifiers(), MatchModifiers::default());
        assert_eq!(rules.house_summary(), "Reglas estándar");
        assert_eq!(rules.series_label(), "Partido único");
    }

    #[test]
    fn cycling_rotates_every_rule() {
        let mut rules = PartyRules::new();
        for rule in PartyRule::ALL {
            let before = rules.value(rule);
            rules.cycle(rule);
            assert_ne!(rules.value(rule), before, "{rule:?} no cambió");
        }
        // El primero a N y el gol de oro se excluyen.
        rules.first_to = Some(3);
        rules.golden_goal = false;
        rules.cycle(PartyRule::GoldenGoal);
        assert!(rules.golden_goal);
        assert_eq!(rules.first_to, None);
        rules.cycle(PartyRule::FirstTo);
        assert_eq!(rules.first_to, Some(1));
        assert!(!rules.golden_goal);
    }

    #[test]
    fn house_rules_translate_to_match_modifiers() {
        let mut rules = PartyRules::new();
        rules.cycle(PartyRule::Offside);
        rules.cycle(PartyRule::Fouls);
        rules.first_to = Some(3);
        rules.ball = BallPreset::Heavy;
        let modifiers = rules.modifiers();
        assert!(modifiers.offside_disabled());
        assert!(!modifiers.fouls_enabled);
        assert!(modifiers.cards_enabled, "las tarjetas siguen activas");
        assert_eq!(modifiers.win_condition, WinCondition::FirstTo(3));
        assert_eq!(modifiers.ball_preset, Some(BallPreset::Heavy));
        let house = rules.house_rules();
        assert!(house.contains(&"Sin offside".to_string()));
        assert!(house.contains(&"Sin faltas".to_string()));
        assert!(house.contains(&"Primero a 3".to_string()));
        assert!(house.contains(&"Balón pesada".to_string()));

        rules.golden_goal = true;
        assert_eq!(rules.modifiers().win_condition, WinCondition::GoldenGoal);
    }

    #[test]
    fn random_draw_is_distinct_and_deterministic() {
        let world = world();
        let first = random_teams(&world, 42).unwrap();
        let again = random_teams(&world, 42).unwrap();
        assert_ne!(first.0, first.1);
        assert_eq!(first, again);
        // Con un mundo vacío no hay sorteo.
        let empty = World::default();
        assert_eq!(random_teams(&empty, 1), None);
    }

    #[test]
    fn series_advances_until_wins_needed() {
        let world = world();
        let mut teams: Vec<TeamId> = world.teams.keys().copied().collect();
        teams.sort();
        let mut party = PartyState::new();
        party.rules.best_of = 3;
        assert!(party.ensure_series(teams[0], teams[1], 7).unwrap());
        // Ya hay serie: no se reinicia en el segundo llamado.
        assert!(!party.ensure_series(teams[0], teams[1], 7).unwrap());
        assert_eq!(
            party.rules.modifiers().win_condition,
            WinCondition::FullTime
        );

        let first = party.record_result(2, 0).unwrap();
        assert_eq!(first.wins_home, 1);
        assert!(!first.finished);
        assert!(first.line(&world, teams[0], teams[1]).contains("1 - 0"));

        let second = party.record_result(0, 1).unwrap();
        assert_eq!((second.wins_home, second.wins_away), (1, 1));

        let third = party.record_result(3, 2).unwrap();
        assert_eq!(third.wins_home, 2);
        assert!(third.finished);
        assert_eq!(third.champion, Some(teams[0]));
        assert!(third
            .line(&world, teams[0], teams[1])
            .contains("Serie terminada"));
        assert_eq!(party.champion(), Some(teams[0]));
        assert!(party.score_line().unwrap().contains("terminada"));
    }

    #[test]
    fn a_draw_does_not_advance_the_series() {
        let world = world();
        let mut teams: Vec<TeamId> = world.teams.keys().copied().collect();
        teams.sort();
        let mut party = PartyState::new();
        party.rules.best_of = 5;
        party.ensure_series(teams[0], teams[1], 3).unwrap();
        assert!(party.record_result(1, 1).is_err());
        assert_eq!(party.series.as_ref().unwrap().games_played, 0);
        assert!(party.last_game.is_none());
    }

    #[test]
    fn single_match_mode_has_no_series() {
        let world = world();
        let mut teams: Vec<TeamId> = world.teams.keys().copied().collect();
        teams.sort();
        let mut party = PartyState::new();
        assert!(!party.ensure_series(teams[0], teams[1], 1).unwrap());
        assert!(party.series.is_none());
        assert!(party.record_result(1, 0).is_err());
        party.rules.best_of = 3;
        party.ensure_series(teams[0], teams[1], 1).unwrap();
        party.record_result(1, 0).unwrap();
        party.rules.best_of = 1;
        assert!(!party.ensure_series(teams[0], teams[1], 1).unwrap());
        assert!(
            party.series.is_none(),
            "volver a partido único baja la serie"
        );
    }
}
