//! Temporada: calendario, resultados y progresión de competiciones.
//!
//! [`Season`] reúne el estado de varias competiciones del [`World`] durante un
//! año. El motor:
//!
//! - arma el calendario de cada competición con [`GameDate`]s sin que un equipo
//!   juegue dos partidos el mismo día (aunque sean de competiciones distintas),
//! - registra [`MatchResult`] ya jugados y actualiza tablas y llaves,
//! - avanza solo las rondas eliminatorias y arma la llave cuando terminan los
//!   grupos,
//! - responde consultas (próximo partido, tabla, clasificados, campeón),
//! - cierra la temporada con ascensos, descensos y clasificados a copas.
//!
//! Decisiones tomadas (el diseño no cierra estos puntos):
//!
//! - Una competición custom sin grupos se juega como liga; con grupos se juega
//!   grupos + eliminación (igual que `CustomCompetitionSpec::to_competition`).
//! - `legs >= 2` significa ida y vuelta, tanto en la fase de grupos como en la
//!   llave.
//! - El motor no simula partidos ni aplica sanciones/sustituciones: solo
//!   contabiliza resultados. Las reglas de puntos salen de `CompetitionRules`.
//! - Es determinista: mismo `World` + misma configuración => mismo calendario.
//! - `Season::to_json` guarda configuración y partidos; las tablas y llaves se
//!   reconstruyen al cargar re-jugando los resultados, así no se duplica estado.

use std::collections::BTreeSet;

use rb_core::json::Json;
use rb_data::international::{
    confederation_of_label, Confederation, InternationalSlot, WORLD_CUP_NAME,
};
use rb_data::jsonable::Jsonable;
use rb_data::{Competition, CompetitionKind, CompetitionRules, World};

use crate::custom::CustomCompetitionSpec;
use crate::fixtures::{round_robin, Fixture};
use crate::knockout::KnockoutBracket;
use crate::result::MatchResult;
use crate::table::{LeagueTable, TableEntry};

pub use rb_core::time::GameDate;
pub use rb_data::{CompetitionId, TeamId};

// ---------------------------------------------------------------------------
// Tipos de datos
// ---------------------------------------------------------------------------

/// Fase de un partido dentro de una competición de temporada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchPhase {
    /// Liga o fase de grupos.
    League,
    /// Llave eliminatoria.
    Knockout,
    /// Partido por el tercer puesto.
    ThirdPlace,
}

impl MatchPhase {
    fn name(self) -> &'static str {
        match self {
            MatchPhase::League => "League",
            MatchPhase::Knockout => "Knockout",
            MatchPhase::ThirdPlace => "ThirdPlace",
        }
    }

    fn from_name(name: &str) -> Result<Self, String> {
        match name {
            "League" => Ok(MatchPhase::League),
            "Knockout" => Ok(MatchPhase::Knockout),
            "ThirdPlace" => Ok(MatchPhase::ThirdPlace),
            other => Err(format!("fase de partido desconocida '{other}'")),
        }
    }
}

/// Partido programado del calendario de una competición.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonMatch {
    /// Ronda del calendario (0-based). En la llave coincide con la ronda.
    pub round: u32,
    pub phase: MatchPhase,
    /// Grupo de la fase de grupos (0-based); `None` en liga pura y llave.
    pub group: Option<u8>,
    /// Ronda de la llave (solo eliminación).
    pub bracket_round: Option<usize>,
    /// Serie dentro de la ronda (solo eliminación).
    pub tie: Option<usize>,
    /// 0 = ida, 1 = vuelta.
    pub leg: u8,
    pub home: TeamId,
    pub away: TeamId,
    pub date: GameDate,
    pub result: Option<MatchResult>,
}

impl SeasonMatch {
    pub fn is_played(&self) -> bool {
        self.result.is_some()
    }

    pub fn involves(&self, team: TeamId) -> bool {
        self.home == team || self.away == team
    }

    /// Ganador del partido, si se puede determinar (penales incluidos).
    pub fn winner(&self) -> Option<TeamId> {
        self.result.and_then(|result| result.winner(self.home, self.away))
    }
}

/// Puntos que otorga cada resultado. Es lo único que la tabla necesita de las
/// reglas de competición, así que se guarda aparte para poder reconstruirla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompetitionPoints {
    pub win: u8,
    pub draw: u8,
    pub loss: u8,
}

impl Default for CompetitionPoints {
    fn default() -> Self {
        Self {
            win: 3,
            draw: 1,
            loss: 0,
        }
    }
}

impl CompetitionPoints {
    pub fn from_rules(rules: &CompetitionRules) -> Self {
        Self {
            win: rules.points_win,
            draw: rules.points_draw,
            loss: rules.points_loss,
        }
    }

    /// Reglas mínimas para instanciar una [`LeagueTable`].
    pub fn rules(self) -> CompetitionRules {
        CompetitionRules {
            points_win: self.win,
            points_draw: self.draw,
            points_loss: self.loss,
            ..CompetitionRules::default()
        }
    }
}

/// Parámetros del calendario y del cierre de temporada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonConfig {
    /// Fecha de la primera jornada.
    pub start: GameDate,
    /// Días entre jornadas de liga/grupos.
    pub league_round_days: i64,
    /// Días entre rondas de la llave.
    pub cup_round_days: i64,
    /// Días entre la ida y la vuelta de una serie.
    pub cup_leg_days: i64,
    /// Ascensos desde la división inferior.
    pub promotion_slots: usize,
    /// Descensos desde la división superior.
    pub relegation_slots: usize,
    /// Cupos a copas continentales que otorga la liga.
    pub continental_slots: usize,
    /// Ventanas reservadas para selecciones. Vacío (default) = calendario de
    /// siempre: ni los partidos de clubes ni los de selecciones cambian.
    ///
    /// Con ventanas configuradas, los partidos de clubes se evitan dentro de
    /// ellas y los de selecciones se programan ahí, así un convocado nunca
    /// juega dos partidos el mismo día (ver [`Season::from_world`]).
    pub international_windows: Vec<InternationalWindow>,
}

impl Default for SeasonConfig {
    fn default() -> Self {
        Self {
            start: GameDate::new(2026, 7, 1),
            league_round_days: 7,
            cup_round_days: 7,
            cup_leg_days: 3,
            promotion_slots: 2,
            relegation_slots: 2,
            continental_slots: 3,
            international_windows: Vec::new(),
        }
    }
}

/// Ventana internacional: rango de fechas reservado para partidos de
/// selecciones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct InternationalWindow {
    pub start: GameDate,
    /// Días de duración (1 = sólo `start`).
    pub days: u32,
}

impl InternationalWindow {
    pub fn new(start: GameDate, days: u32) -> Self {
        Self {
            start,
            days: days.max(1),
        }
    }

    /// Último día de la ventana (inclusive).
    pub fn end(self) -> GameDate {
        self.start
            .add_days(self.days.saturating_sub(1) as i64)
    }

    /// ¿`date` cae dentro de la ventana?
    pub fn contains(self, date: GameDate) -> bool {
        date >= self.start && date <= self.end()
    }
}

/// Estado completo de una competición dentro de la temporada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompetitionSeason {
    pub id: CompetitionId,
    pub name: String,
    pub kind: CompetitionKind,
    /// Papel en el ciclo internacional; `None` = competición de clubes.
    pub international: Option<InternationalSlot>,
    /// ¿Se juega esta temporada?
    ///
    /// Las competiciones internacionales descansan fuera de su año (Mundial
    /// `% 4 == 2`, continentales `% 4 == 0`, eliminatorias `% 4 == 1 y 3`), pero
    /// se mantienen en la lista para no mover los índices que consumen la
    /// carrera y la interfaz.
    pub active: bool,
    /// División (1 = primera). Las custom quedan en 1.
    pub level: u8,
    /// Partidos de cada serie eliminatoria (1 o 2).
    pub legs: u8,
    /// Regla de goles de visitante en la llave.
    pub away_goals: bool,
    pub third_place_match: bool,
    pub neutral_final: bool,
    /// Cantidad de grupos; 0 = liga pura o copa directa.
    pub group_count: u8,
    /// Clasificados por grupo a la llave.
    pub qualify_per_group: u8,
    pub points: CompetitionPoints,
    /// Equipos por grupo. En liga/copa hay un único "grupo" con todos.
    pub groups: Vec<Vec<TeamId>>,
    /// Tabla de cada grupo, actualizada con cada resultado.
    pub tables: Vec<LeagueTable>,
    /// Llave eliminatoria, si la competición la tiene (se arma al terminar los
    /// grupos en los formatos con grupos).
    pub knockout: Option<KnockoutBracket>,
    pub matches: Vec<SeasonMatch>,
    /// Equipos que entraron a la llave (o participantes, en copa directa).
    pub qualifiers: Vec<TeamId>,
    pub champion: Option<TeamId>,
    /// Eliminatorias: competición a la que clasifica esta competencia.
    ///
    /// `None` en torneos finales y en competiciones que no clasifican a nada.
    /// Lo resuelve [`Season::from_world`] según el año del ciclo.
    pub qualifies_to: Option<CompetitionId>,
    /// Eliminatorias: cupos que clasifican. Fase final: máximo de
    /// participantes (`0` = sin límite), usado al armar el campo clasificado.
    pub international_slots: u16,
}

impl CompetitionSeason {
    /// Una competición terminó cuando se jugó todo y, si hay llave, la final.
    ///
    /// Una competición internacional inactiva esta temporada se considera
    /// terminada: no tiene partidos que jugar.
    pub fn is_complete(&self) -> bool {
        if !self.active {
            return true;
        }
        if self.matches.is_empty() || self.matches.iter().any(|m| m.result.is_none()) {
            return false;
        }
        match &self.knockout {
            Some(bracket) => bracket.is_complete(),
            None => true,
        }
    }

    pub fn table(&self, group: usize) -> Option<&LeagueTable> {
        self.tables.get(group)
    }

    /// Tabla ordenada del grupo (vacía si no existe).
    pub fn standings(&self, group: usize) -> Vec<&TableEntry> {
        self.tables
            .get(group)
            .map(|table| table.sorted())
            .unwrap_or_default()
    }
}

/// Temporada completa: año, configuración y competiciones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Season {
    pub year: i32,
    pub config: SeasonConfig,
    pub competitions: Vec<CompetitionSeason>,
}

/// Campeón de una competición de la temporada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompetitionChampion {
    pub competition: CompetitionId,
    pub team: TeamId,
}

/// Resultado del cierre de temporada.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeasonReport {
    /// Temporada jugada que produjo el reporte (la usan las ediciones
    /// internacionales para saber a qué año pertenecen).
    pub year: i32,
    pub champions: Vec<CompetitionChampion>,
    pub promoted: Vec<TeamId>,
    pub relegated: Vec<TeamId>,
    /// Clasificados a copas: cupos de la liga + campeones de copa.
    pub cup_qualifiers: Vec<TeamId>,
    /// Selecciones participantes/clasificadas de cada competición
    /// internacional, por id de competición.
    ///
    /// En la Fase 1 son los participantes de la edición jugada. Cuando existan
    /// eliminatorias (Fase 3) serán los equipos que se clasifiquen. Lo consume
    /// [`apply_international_changes`].
    pub qualified: std::collections::BTreeMap<CompetitionId, Vec<TeamId>>,
}

// ---------------------------------------------------------------------------
// Construcción y calendario
// ---------------------------------------------------------------------------

impl Season {
    pub fn new(year: i32, config: SeasonConfig) -> Self {
        Self {
            year,
            config,
            competitions: Vec::new(),
        }
    }

    /// Arma una temporada con todas las competiciones jugables del [`World`].
    ///
    /// Se omiten los amistosos y las competiciones con menos de 2 equipos
    /// (no se pueden jugar). El orden de alta es el orden del `BTreeMap` de
    /// competiciones, así que el calendario es determinista.
    ///
    /// Para las competiciones internacionales:
    /// - La fase final (Mundial y continentales) usa los clasificados guardados
    ///   en [`rb_data::international::InternationalState::editions`] por la
    ///   temporada de eliminatorias anterior; si no hay edición, juegan todas.
    /// - Las eliminatorias resuelven a qué fase final clasifican en este año
    ///   del ciclo y cuántos cupos hay. Si entran todas, la eliminatoria no se
    ///   juega (queda inactiva) y la fase final recibe a todas.
    pub fn from_world(world: &World, year: i32, config: SeasonConfig) -> Result<Self, String> {
        let mut season = Self::new(year, config);
        let ids: Vec<CompetitionId> = world.competitions.keys().copied().collect();
        for id in ids {
            let mut competition = world
                .competition(id)
                .ok_or_else(|| format!("competición {id} inexistente"))?
                .clone();
            if competition.kind == CompetitionKind::Friendly {
                continue;
            }
            if unique_teams(&competition.teams).len() < 2 {
                continue;
            }
            // El ciclo internacional sólo decide si se juega; la competición
            // se agrega igual (inactiva) para no mover los índices.
            let international = world.international_slot(id);
            let cycle_active = world.international_active(id, year);
            let mut active = cycle_active;
            let mut teams = competition.teams.clone();
            let mut qualifies_to = None;
            let mut international_slots = 0;
            let confederation = confederation_of_label(&competition.country);

            match international {
                Some(InternationalSlot::WorldCup) => {
                    international_slots = world.international.config.world_cup_slots;
                    if active {
                        teams = edition_teams(world, id, year).unwrap_or(teams);
                    }
                }
                Some(InternationalSlot::Continental) => {
                    if let Some(confederation) = confederation {
                        international_slots = world
                            .international
                            .config
                            .continental_slots
                            .get(&confederation)
                            .copied()
                            .unwrap_or(0);
                    }
                    if active {
                        teams = edition_teams(world, id, year).unwrap_or(teams);
                    }
                }
                Some(InternationalSlot::Qualifiers) if cycle_active => {
                    let target =
                        confederation.and_then(|confederation| {
                            qualifier_target(world, confederation, year)
                        });
                    match (confederation, target) {
                        (Some(confederation), Some((target, target_slot))) => {
                            let slots = match target_slot {
                                InternationalSlot::WorldCup => world
                                    .international
                                    .config
                                    .world_cup_slots_for(confederation),
                                InternationalSlot::Continental => world
                                    .international
                                    .config
                                    .continental_slots_for(confederation),
                                _ => None,
                            };
                            match slots {
                                // Sin cupos: no se juega, pero la confederación
                                // queda fuera de la fase final.
                                Some(0) => {
                                    qualifies_to = Some(target);
                                    active = false;
                                }
                                Some(slots) if unique_teams(&teams).len() > slots as usize => {
                                    qualifies_to = Some(target);
                                    international_slots = slots;
                                }
                                // Entran todas: no hace falta eliminatoria.
                                _ => active = false,
                            }
                        }
                        _ => active = false,
                    }
                }
                _ => {}
            }

            competition.teams = teams;
            season.add_competition_state(
                &competition,
                None,
                international,
                active,
                qualifies_to,
                international_slots,
            )?;
        }
        Ok(season)
    }

    /// Agrega una competición del mundo a la temporada y programa su calendario.
    /// Devuelve el índice interno de la competición dentro de `self.competitions`.
    pub fn add_competition(&mut self, world: &World, id: CompetitionId) -> Result<usize, String> {
        let international = world.international_slot(id);
        let active = world.international_active(id, self.year);
        self.add_competition_entry(world, id, international, active)
    }

    fn add_competition_entry(
        &mut self,
        world: &World,
        id: CompetitionId,
        international: Option<InternationalSlot>,
        active: bool,
    ) -> Result<usize, String> {
        let competition = world
            .competition(id)
            .ok_or_else(|| format!("competición {id} inexistente"))?
            .clone();
        self.add_competition_state(&competition, None, international, active, None, 0)
    }

    /// Agrega una competición personalizada definida por el usuario.
    ///
    /// Con `group_count > 0` se juega grupos + eliminación; sin grupos se juega
    /// como liga (ida y/o vuelta según `spec.legs`).
    pub fn add_custom(
        &mut self,
        spec: &CustomCompetitionSpec,
        id: CompetitionId,
    ) -> Result<usize, String> {
        let problems = spec.validate();
        if !problems.is_empty() {
            return Err(format!(
                "competición custom inválida: {}",
                problems.join("; ")
            ));
        }
        let competition = spec.to_competition(id);
        let groups = if spec.group_count > 0 {
            Some(spec.build_groups())
        } else {
            None
        };
        self.add_competition_state(&competition, groups, None, true, None, 0)
    }

    fn add_competition_state(
        &mut self,
        competition: &Competition,
        groups_override: Option<Vec<Vec<TeamId>>>,
        international: Option<InternationalSlot>,
        active: bool,
        qualifies_to: Option<CompetitionId>,
        international_slots: u16,
    ) -> Result<usize, String> {
        if self.competitions.iter().any(|c| c.id == competition.id) {
            return Err(format!(
                "la competición {} ya está en la temporada",
                competition.id
            ));
        }

        let teams = unique_teams(&competition.teams);
        if teams.len() < 2 {
            return Err(format!(
                "la competición {} necesita al menos 2 equipos",
                competition.id
            ));
        }

        let format = &competition.format;
        let legs = format.legs.max(1);
        let direct_knockout = matches!(
            competition.kind,
            CompetitionKind::Cup | CompetitionKind::SuperCup
        );

        // Cantidad efectiva de grupos: nunca más de un grupo por cada 2 equipos.
        let group_count = if direct_knockout {
            0
        } else if competition.has_groups() {
            format
                .group_count
                .max(1)
                .min((teams.len() / 2).max(1) as u8)
        } else {
            0
        };

        let groups = match groups_override {
            Some(groups) if !groups.is_empty() => groups,
            _ => {
                if group_count > 1 {
                    split_groups(&teams, group_count)
                } else {
                    vec![teams.clone()]
                }
            }
        };
        if groups.iter().any(|group| group.is_empty()) {
            return Err(format!("la competición {} tiene grupos vacíos", competition.id));
        }

        let min_group_size = groups.iter().map(|g| g.len()).min().unwrap_or(0);
        let qualify_per_group = if group_count > 0 {
            // Al menos 2 clasificados en total para poder armar una llave.
            let mut qualify = format.qualify_per_group.max(1).min(min_group_size as u8);
            if groups.len() as u8 * qualify < 2 {
                qualify = 2.min(min_group_size as u8).max(1);
            }
            qualify
        } else {
            0
        };

        let points = CompetitionPoints::from_rules(&competition.rules);
        let rules = competition.rules.clone();
        let tables = groups
            .iter()
            .map(|group| LeagueTable::new(group, &rules))
            .collect();

        self.competitions.push(CompetitionSeason {
            id: competition.id,
            name: competition.name.clone(),
            kind: competition.kind,
            international,
            active,
            level: competition.level.max(1),
            legs,
            away_goals: competition.rules.away_goals,
            third_place_match: format.third_place_match,
            neutral_final: format.neutral_final,
            group_count,
            qualify_per_group,
            points,
            groups,
            tables,
            knockout: None,
            matches: Vec::new(),
            qualifiers: Vec::new(),
            champion: None,
            qualifies_to,
            international_slots,
        });
        let index = self.competitions.len() - 1;

        if !active {
            // Fuera de su año la competición internacional descansa: queda en la
            // lista con sus grupos/tablas vacías y sin partidos.
            return Ok(index);
        }

        if direct_knockout {
            self.start_knockout_with_seeds(index, teams)?;
        } else {
            self.schedule_group_stage(index);
        }
        Ok(index)
    }

    /// Programa la liga o la fase de grupos usando `fixtures::round_robin`.
    fn schedule_group_stage(&mut self, index: usize) {
        let (groups, double) = {
            let competition = &self.competitions[index];
            (competition.groups.clone(), competition.legs >= 2)
        };
        let rounds_per_group: Vec<Vec<Vec<Fixture>>> = groups
            .iter()
            .map(|group| round_robin(group, double))
            .collect();
        let max_rounds = rounds_per_group.iter().map(|rounds| rounds.len()).max().unwrap_or(0);

        let round_days = self.config.league_round_days.max(1);
        let mut last_date: Option<GameDate> = None;
        let mut matches = Vec::new();
        for round in 0..max_rounds {
            let mut round_fixtures: Vec<(u8, TeamId, TeamId)> = Vec::new();
            for (group_index, rounds) in rounds_per_group.iter().enumerate() {
                if let Some(fixtures) = rounds.get(round) {
                    for fixture in fixtures {
                        round_fixtures.push((group_index as u8, fixture.home, fixture.away));
                    }
                }
            }
            if round_fixtures.is_empty() {
                continue;
            }
            let teams_in_round: Vec<TeamId> = round_fixtures
                .iter()
                .flat_map(|(_, home, away)| [*home, *away])
                .collect();
            let mut candidate = self.config.start.add_days(round_days * round as i64);
            if let Some(last) = last_date {
                // Nunca programar una jornada antes que la anterior aunque la
                // cancha esté congestionada.
                if candidate <= last {
                    candidate = last.add_days(1);
                }
            }
            let date = self.pick_free_date(index, &teams_in_round, candidate);
            last_date = Some(date);
            for (group, home, away) in round_fixtures {
                matches.push(SeasonMatch {
                    round: round as u32,
                    phase: MatchPhase::League,
                    group: Some(group),
                    bracket_round: None,
                    tie: None,
                    leg: 0,
                    home,
                    away,
                    date,
                    result: None,
                });
            }
        }
        self.competitions[index].matches.extend(matches);
    }

    /// Primer día de ventana en o después de `date`, si queda alguna.
    fn next_window_date(&self, date: GameDate) -> Option<GameDate> {
        let mut best: Option<GameDate> = None;
        for window in &self.config.international_windows {
            let candidate = if window.contains(date) {
                Some(date)
            } else if window.start > date {
                Some(window.start)
            } else {
                None
            };
            if let Some(candidate) = candidate {
                best = Some(best.map_or(candidate, |current| current.min(candidate)));
            }
        }
        best
    }

    /// Primer día fuera de toda ventana en o después de `date`.
    fn skip_windows(&self, mut date: GameDate) -> GameDate {
        loop {
            match self
                .config
                .international_windows
                .iter()
                .find(|window| window.contains(date))
            {
                // Las ventanas pueden solaparse: `end + 1` siempre avanza.
                Some(window) => date = window.end().add_days(1),
                None => return date,
            }
        }
    }

    /// Primera fecha libre (a partir de `candidate`) en la que ninguno de los
    /// equipos indicados ya juega ese día. Avanza de a un día.
    ///
    /// Con ventanas internacionales configuradas, los partidos de clubes se
    /// corren fuera de ellas y los de selecciones se acercan a la próxima
    /// ventana. Sin ventanas (default) el comportamiento es el de siempre.
    fn pick_free_date(&self, index: usize, teams: &[TeamId], mut candidate: GameDate) -> GameDate {
        let international = self.competitions[index].international.is_some();
        let has_windows = !self.config.international_windows.is_empty();
        // Cota de seguridad: con partidos finitos siempre hay un día libre.
        for _ in 0..(366 * 20) {
            if has_windows {
                if international {
                    // Sin ventanas futuras se juega donde haya lugar: es una
                    // limitación conocida de una configuración con pocas fechas.
                    if let Some(date) = self.next_window_date(candidate) {
                        candidate = date;
                    }
                } else {
                    candidate = self.skip_windows(candidate);
                }
            }
            let busy = self.competitions.iter().any(|competition| {
                competition.matches.iter().any(|m| {
                    m.date == candidate && teams.iter().any(|team| m.involves(*team))
                })
            });
            if !busy {
                return candidate;
            }
            candidate = candidate.add_days(1);
        }
        candidate
    }

    /// Crea la llave con los equipos ya sembrados y programa sus partidos.
    fn start_knockout_with_seeds(
        &mut self,
        index: usize,
        seeded: Vec<TeamId>,
    ) -> Result<(), String> {
        if seeded.len() < 2 {
            return Err("la llave necesita al menos 2 equipos".into());
        }
        let (legs, away_goals, third_place_match) = {
            let competition = &self.competitions[index];
            (
                competition.legs,
                competition.away_goals,
                competition.third_place_match,
            )
        };
        let bracket = KnockoutBracket::new(&seeded, legs, away_goals, third_place_match)?;
        self.competitions[index].qualifiers = seeded;
        self.competitions[index].knockout = Some(bracket);
        self.ensure_knockout_matches(index);
        self.update_knockout_champion(index);
        Ok(())
    }

    /// Fecha base de la próxima ronda de llave: después del último partido de
    /// esta competición (o el inicio de temporada si todavía no jugó).
    fn knockout_base_date(&self, index: usize) -> GameDate {
        let competition = &self.competitions[index];
        match competition.matches.iter().map(|m| m.date).max() {
            Some(last) => last.add_days(self.config.cup_round_days.max(1)),
            None => self.config.start,
        }
    }

    /// Programa los partidos que falten de la llave (ida y vuelta de cada serie
    /// lista, más el tercer puesto si está habilitado). Es idempotente.
    fn ensure_knockout_matches(&mut self, index: usize) {
        let base = self.knockout_base_date(index);
        let round_days = self.config.cup_round_days.max(1);
        let leg_days = self.config.cup_leg_days.max(1);
        // (ronda, serie, partido, fase, local, visitante, fecha candidata)
        let mut pending: Vec<(usize, usize, u8, MatchPhase, TeamId, TeamId, GameDate)> = Vec::new();

        {
            let competition = &self.competitions[index];
            let Some(bracket) = &competition.knockout else {
                return;
            };
            for (round_index, round) in bracket.rounds.iter().enumerate() {
                for (tie_index, tie) in round.ties.iter().enumerate() {
                    let (Some(team_a), Some(team_b)) = (tie.team_a, tie.team_b) else {
                        continue;
                    };
                    if tie.winner.is_some() {
                        continue;
                    }
                    for leg in 0..tie.expected_legs {
                        let already_scheduled = competition.matches.iter().any(|m| {
                            m.phase == MatchPhase::Knockout
                                && m.bracket_round == Some(round_index)
                                && m.tie == Some(tie_index)
                                && m.leg == leg
                        });
                        if already_scheduled {
                            continue;
                        }
                        let (home, away) = if leg % 2 == 0 {
                            (team_a, team_b)
                        } else {
                            (team_b, team_a)
                        };
                        let date = base
                            .add_days(round_index as i64 * round_days + leg as i64 * leg_days);
                        pending.push((
                            round_index,
                            tie_index,
                            leg,
                            MatchPhase::Knockout,
                            home,
                            away,
                            date,
                        ));
                    }
                }
            }
            if competition.third_place_match {
                if let Some(tie) = &bracket.third_place {
                    if tie.winner.is_none() {
                        if let (Some(team_a), Some(team_b)) = (tie.team_a, tie.team_b) {
                            let already_scheduled = competition
                                .matches
                                .iter()
                                .any(|m| m.phase == MatchPhase::ThirdPlace);
                            if !already_scheduled {
                                // El tercer puesto se juega en la misma fecha
                                // que la final (equipos distintos).
                                let round = bracket.rounds.len().saturating_sub(1);
                                let date = base.add_days(round as i64 * round_days);
                                pending.push((
                                    round,
                                    0,
                                    0,
                                    MatchPhase::ThirdPlace,
                                    team_a,
                                    team_b,
                                    date,
                                ));
                            }
                        }
                    }
                }
            }
        }

        for (round, tie, leg, phase, home, away, candidate) in pending {
            let date = self.pick_free_date(index, &[home, away], candidate);
            self.competitions[index].matches.push(SeasonMatch {
                round: round as u32,
                phase,
                group: None,
                bracket_round: Some(round),
                tie: Some(tie),
                leg,
                home,
                away,
                date,
                result: None,
            });
        }
    }

    fn update_knockout_champion(&mut self, index: usize) {
        let champion = self.competitions[index]
            .knockout
            .as_ref()
            .and_then(|bracket| bracket.champion());
        if champion.is_some() {
            self.competitions[index].champion = champion;
        }
    }

    /// Siembra de la llave a partir de las tablas de grupo: primero los
    /// primeros de cada grupo, después los segundos, etc.
    fn group_qualified_seeds(&self, index: usize) -> Vec<TeamId> {
        let competition = &self.competitions[index];
        let mut seeded = Vec::new();
        for position in 0..competition.qualify_per_group as usize {
            for table in &competition.tables {
                let sorted = table.sorted();
                if let Some(entry) = sorted.get(position) {
                    if !seeded.contains(&entry.team) {
                        seeded.push(entry.team);
                    }
                }
            }
        }
        seeded
    }

    /// Llamado después de cada resultado de liga/grupos.
    fn after_group_match(&mut self, index: usize) -> Result<(), String> {
        let (group_stage_done, needs_knockout) = {
            let competition = &self.competitions[index];
            let league_matches: Vec<&SeasonMatch> = competition
                .matches
                .iter()
                .filter(|m| m.phase == MatchPhase::League)
                .collect();
            let done = !league_matches.is_empty()
                && league_matches.iter().all(|m| m.result.is_some());
            let needs_knockout = done
                && competition.knockout.is_none()
                && competition.group_count > 0
                && competition.qualify_per_group > 0;
            (done, needs_knockout)
        };
        if !group_stage_done {
            return Ok(());
        }
        if needs_knockout {
            let seeded = self.group_qualified_seeds(index);
            self.start_knockout_with_seeds(index, seeded)?;
        } else if self.competitions[index].knockout.is_none() {
            // Liga pura: el campeón es el líder de la tabla.
            let champion = self.competitions[index]
                .tables
                .first()
                .and_then(|table| table.sorted().first().map(|entry| entry.team));
            self.competitions[index].champion = champion;
        }
        Ok(())
    }

    /// Llamado después de cada resultado de llave.
    fn after_knockout_match(&mut self, index: usize) {
        self.ensure_knockout_matches(index);
        self.update_knockout_champion(index);
    }
}

// ---------------------------------------------------------------------------
// Resultados y consultas
// ---------------------------------------------------------------------------

impl Season {
    /// Registra el resultado de un partido programado y actualiza tabla/llave.
    ///
    /// En series de ida y vuelta hay que respetar el orden de los partidos.
    /// Si la serie queda empatada hace falta una definición por penales en el
    /// último partido (o goles de visitante, si la competición lo habilita).
    pub fn record_result(
        &mut self,
        competition: CompetitionId,
        match_index: usize,
        result: MatchResult,
    ) -> Result<(), String> {
        let index = self
            .competition_index(competition)
            .ok_or_else(|| format!("la competición {competition} no está en la temporada"))?;
        let (phase, group, bracket_round, tie, leg, home, away) = {
            let m = self.competitions[index]
                .matches
                .get(match_index)
                .ok_or_else(|| format!("partido {match_index} inexistente"))?;
            if m.result.is_some() {
                return Err("ese partido ya tiene resultado".into());
            }
            (m.phase, m.group, m.bracket_round, m.tie, m.leg, m.home, m.away)
        };

        match phase {
            MatchPhase::League => {
                let group_index = group.unwrap_or(0) as usize;
                let table = self.competitions[index]
                    .tables
                    .get_mut(group_index)
                    .ok_or_else(|| format!("grupo {group_index} inexistente"))?;
                table.record(home, away, result.home_goals, result.away_goals)?;
                self.competitions[index].matches[match_index].result = Some(result);
                self.after_group_match(index)?;
            }
            MatchPhase::Knockout => {
                let round = bracket_round.ok_or("el partido no pertenece a una ronda de llave")?;
                let tie_index = tie.ok_or("el partido no pertenece a una serie")?;
                let bracket = self.competitions[index]
                    .knockout
                    .as_ref()
                    .ok_or("la competición no tiene llave")?;
                // Se resuelve sobre una copia: si la serie no se puede resolver
                // (por ejemplo, empate sin penales) no queda estado a medias.
                let mut trial = bracket.clone();
                {
                    let current = trial
                        .rounds
                        .get(round)
                        .and_then(|r| r.ties.get(tie_index))
                        .ok_or("serie inexistente")?;
                    if current.legs.len() != leg as usize {
                        return Err(format!(
                            "hay que jugar los partidos de la serie en orden (ronda {round}, serie {tie_index}, partido {leg}, jugados {})",
                            current.legs.len()
                        ));
                    }
                }
                trial.record_leg(round, tie_index, result).map_err(|e| {
                    format!("{e} (ronda {round}, serie {tie_index}, partido {leg})")
                })?;
                self.competitions[index].knockout = Some(trial);
                self.competitions[index].matches[match_index].result = Some(result);
                self.after_knockout_match(index);
            }
            MatchPhase::ThirdPlace => {
                let bracket = self.competitions[index]
                    .knockout
                    .as_ref()
                    .ok_or("la competición no tiene llave")?;
                let mut trial = bracket.clone();
                trial.record_third_place(result)?;
                self.competitions[index].knockout = Some(trial);
                self.competitions[index].matches[match_index].result = Some(result);
                self.after_knockout_match(index);
            }
        }
        Ok(())
    }

    /// Atajo para registrar un marcador sin penales.
    pub fn record_score(
        &mut self,
        competition: CompetitionId,
        match_index: usize,
        home_goals: u8,
        away_goals: u8,
    ) -> Result<(), String> {
        self.record_result(
            competition,
            match_index,
            MatchResult::new(home_goals, away_goals),
        )
    }

    pub fn competition_index(&self, id: CompetitionId) -> Option<usize> {
        self.competitions.iter().position(|c| c.id == id)
    }

    pub fn competition(&self, id: CompetitionId) -> Option<&CompetitionSeason> {
        self.competitions.iter().find(|c| c.id == id)
    }

    pub fn competition_mut(&mut self, id: CompetitionId) -> Option<&mut CompetitionSeason> {
        self.competitions.iter_mut().find(|c| c.id == id)
    }

    pub fn match_at(
        &self,
        competition: CompetitionId,
        index: usize,
    ) -> Option<&SeasonMatch> {
        self.competition(competition)
            .and_then(|c| c.matches.get(index))
    }

    /// Próximo partido pendiente de un equipo (el más cercano por fecha).
    pub fn next_match(&self, team: TeamId) -> Option<&SeasonMatch> {
        self.competitions
            .iter()
            .flat_map(|competition| competition.matches.iter())
            .filter(|m| m.result.is_none() && m.involves(team))
            .min_by_key(|m| m.date)
    }

    /// Todos los partidos de un equipo, ordenados por fecha y ronda.
    pub fn matches_of(&self, team: TeamId) -> Vec<&SeasonMatch> {
        let mut matches: Vec<&SeasonMatch> = self
            .competitions
            .iter()
            .flat_map(|competition| competition.matches.iter())
            .filter(|m| m.involves(team))
            .collect();
        matches.sort_by_key(|m| (m.date, m.round));
        matches
    }

    /// Tabla de posiciones de un grupo (0 en liga pura).
    pub fn table(&self, competition: CompetitionId, group: usize) -> Option<&LeagueTable> {
        self.competition(competition)
            .and_then(|c| c.tables.get(group))
    }

    /// Tabla ordenada de un grupo.
    pub fn standings(
        &self,
        competition: CompetitionId,
        group: usize,
    ) -> Option<Vec<&TableEntry>> {
        self.table(competition, group).map(|table| table.sorted())
    }

    /// Clasificados a la llave (o participantes de una copa directa).
    pub fn qualifiers(&self, competition: CompetitionId) -> Vec<TeamId> {
        self.competition(competition)
            .map(|c| c.qualifiers.clone())
            .unwrap_or_default()
    }

    /// Orden de mérito de una eliminatoria para repartir sus cupos.
    ///
    /// En liga es la tabla ordenada. Con grupos (y eventual llave) van primero
    /// los equipos que entraron a la llave y después el resto por posición de
    /// grupo. Es determinista: desempata la propia [`LeagueTable`].
    fn qualifier_order(&self, competition: &CompetitionSeason) -> Vec<TeamId> {
        let mut order: Vec<TeamId> = Vec::new();
        if competition.knockout.is_some() {
            for team in &competition.qualifiers {
                if !order.contains(team) {
                    order.push(*team);
                }
            }
        }
        let max_position = competition
            .tables
            .iter()
            .map(|table| table.entries().len())
            .max()
            .unwrap_or(0);
        for position in 0..max_position {
            for table in &competition.tables {
                if let Some(entry) = table.sorted().get(position) {
                    if !order.contains(&entry.team) {
                        order.push(entry.team);
                    }
                }
            }
        }
        order
    }

    pub fn champion(&self, competition: CompetitionId) -> Option<TeamId> {
        self.competition(competition).and_then(|c| c.champion)
    }

    /// ¿Se jugó todo? (incluye el tercer puesto si estaba programado).
    pub fn is_complete(&self) -> bool {
        !self.competitions.is_empty() && self.competitions.iter().all(|c| c.is_complete())
    }

    pub fn match_count(&self) -> usize {
        self.competitions.iter().map(|c| c.matches.len()).sum()
    }

    pub fn played_count(&self) -> usize {
        self.competitions
            .iter()
            .map(|c| c.matches.iter().filter(|m| m.result.is_some()).count())
            .sum()
    }

    /// Primera y última fecha programadas.
    pub fn date_range(&self) -> Option<(GameDate, GameDate)> {
        let mut dates = self
            .competitions
            .iter()
            .flat_map(|competition| competition.matches.iter().map(|m| m.date));
        let first = dates.next()?;
        let mut min = first;
        let mut max = first;
        for date in dates {
            if date < min {
                min = date;
            }
            if date > max {
                max = date;
            }
        }
        Some((min, max))
    }

    /// Cierra la temporada: campeones, ascensos/descensos y clasificados a copas.
    ///
    /// Solo participan las competiciones de tipo [`CompetitionKind::League`]:
    /// se ordenan por división y cada par consecutivo genera descensos de la
    /// superior y ascensos de la inferior. Los cupos de copa salen de la primera
    /// división más el campeón de cada copa.
    pub fn finish(&self) -> Result<SeasonReport, String> {
        if !self.is_complete() {
            return Err("la temporada todavía tiene partidos pendientes".into());
        }
        let mut champions = Vec::new();
        for competition in &self.competitions {
            // Una eliminatoria no reparte título: su "campeón" es el líder de
            // la tabla y no cuenta como trofeo internacional.
            if competition.international == Some(InternationalSlot::Qualifiers) {
                continue;
            }
            if let Some(team) = competition.champion {
                champions.push(CompetitionChampion {
                    competition: competition.id,
                    team,
                });
            }
        }

        let mut leagues: Vec<&CompetitionSeason> = self
            .competitions
            .iter()
            .filter(|c| c.kind == CompetitionKind::League)
            .collect();
        leagues.sort_by_key(|c| c.level);

        let mut promoted = Vec::new();
        let mut relegated = Vec::new();
        for pair in leagues.windows(2) {
            let higher = pair[0];
            let lower = pair[1];
            if let Some(table) = higher.tables.first() {
                relegated.extend(table.bottom(self.config.relegation_slots));
            }
            if let Some(table) = lower.tables.first() {
                promoted.extend(table.qualifiers(self.config.promotion_slots));
            }
        }

        let mut cup_qualifiers = Vec::new();
        if let Some(top) = leagues.first().and_then(|league| league.tables.first()) {
            push_unique(
                &mut cup_qualifiers,
                top.qualifiers(self.config.continental_slots),
            );
        }
        for competition in &self.competitions {
            if competition.kind == CompetitionKind::Cup {
                if let Some(team) = competition.champion {
                    push_unique(&mut cup_qualifiers, vec![team]);
                }
            }
        }

        // Edición internacional jugada: participantes reales de cada fase
        // final activa (ya recortados a los clasificados por `from_world`).
        let mut qualified: std::collections::BTreeMap<CompetitionId, Vec<TeamId>> =
            std::collections::BTreeMap::new();
        for competition in &self.competitions {
            if !competition.active {
                continue;
            }
            if !matches!(
                competition.international,
                Some(InternationalSlot::WorldCup | InternationalSlot::Continental)
            ) {
                continue;
            }
            let mut teams: Vec<TeamId> =
                competition.groups.iter().flatten().copied().collect();
            teams.sort();
            teams.dedup();
            if !teams.is_empty() {
                qualified.insert(competition.id, teams);
            }
        }

        // Eliminatorias: arma el campo de la próxima fase final con los
        // clasificados reales (mejores posiciones de cada confederación).
        //
        // El campo es el de la fase final menos las selecciones que jugaron
        // eliminatorias, más los cupos clasificados. Las confederaciones donde
        // entran todas no tienen eliminatoria y conservan a todos sus equipos.
        let mut by_target: std::collections::BTreeMap<
            CompetitionId,
            Vec<&CompetitionSeason>,
        > = std::collections::BTreeMap::new();
        for competition in &self.competitions {
            if let Some(target) = competition.qualifies_to {
                by_target.entry(target).or_default().push(competition);
            }
        }
        for (target, qualifiers) in by_target {
            // Si la fase final se juega en esta misma temporada, el campo real
            // ya está en `qualified` y no se toca.
            if self.competition(target).is_some_and(|c| c.active) {
                continue;
            }
            let Some(final_pool) = self
                .competition(target)
                .map(|c| unique_teams(&c.groups.iter().flatten().copied().collect::<Vec<_>>()))
            else {
                continue;
            };
            if final_pool.is_empty() {
                continue;
            }
            let mut excluded = BTreeSet::new();
            let mut classified: Vec<TeamId> = Vec::new();
            for qualifier in &qualifiers {
                let pool = unique_teams(
                    &qualifier
                        .groups
                        .iter()
                        .flatten()
                        .copied()
                        .collect::<Vec<_>>(),
                );
                excluded.extend(pool.iter().copied());
                if !qualifier.active {
                    continue;
                }
                for team in self
                    .qualifier_order(qualifier)
                    .into_iter()
                    .take(qualifier.international_slots as usize)
                {
                    if !classified.contains(&team) {
                        classified.push(team);
                    }
                }
            }
            let mut included: BTreeSet<TeamId> = final_pool
                .iter()
                .copied()
                .filter(|team| !excluded.contains(team))
                .collect();
            included.extend(classified);
            let mut field: Vec<TeamId> = final_pool
                .into_iter()
                .filter(|team| included.contains(team))
                .collect();
            // Sólo se recorta si hubo eliminatorias (cupos gestionados): con 8
            // selecciones o menos juegan todas aunque los cupos sean menores.
            if !qualifiers.is_empty() {
                if let Some(capacity) = self
                    .competition(target)
                    .map(|c| c.international_slots as usize)
                    .filter(|capacity| *capacity > 0)
                {
                    field.truncate(capacity);
                }
            }
            if !field.is_empty() {
                qualified.insert(target, field);
            }
        }

        Ok(SeasonReport {
            year: self.year,
            champions,
            promoted,
            relegated,
            cup_qualifiers,
            qualified,
        })
    }
}

/// Aplica el reporte de fin de temporada al estado internacional del mundo.
///
/// Guarda la edición jugada de cada competición internacional: temporada,
/// participantes (`qualified`) y campeón. Es análoga a `apply_division_changes`
/// de la carrera y se llama desde `Career::next_season` (rb-ui) antes de
/// avanzar la temporada:
///
/// ```ignore
/// apply_international_changes(world, &report);
/// apply_division_changes(world, &report);
/// ```
pub fn apply_international_changes(world: &mut World, report: &SeasonReport) {
    // La temporada del reporte manda sobre `meta.season` (que puede estar
    // desfasado en un test o una carga vieja). El fallback conserva el
    // comportamiento anterior para reportes armados a mano.
    let season = if report.year == 0 {
        world.meta.season
    } else {
        report.year
    };
    let champions: std::collections::BTreeMap<CompetitionId, TeamId> = report
        .champions
        .iter()
        .map(|champion| (champion.competition, champion.team))
        .collect();
    for (competition, teams) in &report.qualified {
        if world.competition(*competition).is_none() {
            continue;
        }
        let champion = champions.get(competition).copied();
        let edition = world
            .international
            .editions
            .entry(*competition)
            .or_default();
        edition.season = season;
        edition.teams = teams.clone();
        edition.champion = champion;
    }
}

// ---------------------------------------------------------------------------
// Serialización JSON (rb_core::json)
// ---------------------------------------------------------------------------

impl Season {
    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("year".into(), Json::Num(self.year as f64)),
            ("config".into(), self.config.to_json()),
            (
                "competitions".into(),
                Json::Arr(self.competitions.iter().map(|c| c.to_json()).collect()),
            ),
        ])
    }

    pub fn from_json(j: &Json) -> Result<Self, String> {
        let year = json_i32(json_field(j, "year")?)?;
        let config = SeasonConfig::from_json(json_field(j, "config")?)?;
        let competitions: Vec<CompetitionSeason> =
            json_array(json_field(j, "competitions")?)?
                .iter()
                .map(CompetitionSeason::from_json)
                .collect::<Result<_, _>>()?;
        let mut seen = BTreeSet::new();
        for competition in &competitions {
            if !seen.insert(competition.id) {
                return Err(format!("competición repetida en la temporada: {}", competition.id));
            }
        }
        Ok(Self {
            year,
            config,
            competitions,
        })
    }

    pub fn save(&self, path: impl AsRef<std::path::Path>) -> Result<(), String> {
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

    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        let json = rb_core::json::parse(&text)
            .map_err(|e| format!("JSON inválido en {}: {e}", path.display()))?;
        Self::from_json(&json)
    }
}

impl SeasonConfig {
    fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("start".into(), date_to_json(self.start)),
            (
                "league_round_days".into(),
                Json::Num(self.league_round_days as f64),
            ),
            (
                "cup_round_days".into(),
                Json::Num(self.cup_round_days as f64),
            ),
            ("cup_leg_days".into(), Json::Num(self.cup_leg_days as f64)),
            (
                "promotion_slots".into(),
                Json::Num(self.promotion_slots as f64),
            ),
            (
                "relegation_slots".into(),
                Json::Num(self.relegation_slots as f64),
            ),
            (
                "continental_slots".into(),
                Json::Num(self.continental_slots as f64),
            ),
            (
                "international_windows".into(),
                Json::Arr(
                    self.international_windows
                        .iter()
                        .map(|window| window_to_json(*window))
                        .collect(),
                ),
            ),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            start: date_from_json(json_field(j, "start")?)?,
            league_round_days: json_i64(json_field(j, "league_round_days")?)?,
            cup_round_days: json_i64(json_field(j, "cup_round_days")?)?,
            cup_leg_days: json_i64(json_field(j, "cup_leg_days")?)?,
            promotion_slots: json_usize(json_field(j, "promotion_slots")?)?,
            relegation_slots: json_usize(json_field(j, "relegation_slots")?)?,
            continental_slots: json_usize(json_field(j, "continental_slots")?)?,
            international_windows: match j.get("international_windows") {
                Some(value) => json_array(value)?
                    .iter()
                    .map(window_from_json)
                    .collect::<Result<_, _>>()?,
                None => Vec::new(),
            },
        })
    }
}

impl CompetitionSeason {
    fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("id".into(), Json::Num(self.id.0 as f64)),
            ("name".into(), Json::Str(self.name.clone())),
            ("kind".into(), Json::Str(kind_name(self.kind).into())),
            ("level".into(), Json::Num(self.level as f64)),
            ("legs".into(), Json::Num(self.legs as f64)),
            ("away_goals".into(), Json::Bool(self.away_goals)),
            (
                "third_place_match".into(),
                Json::Bool(self.third_place_match),
            ),
            ("neutral_final".into(), Json::Bool(self.neutral_final)),
            ("group_count".into(), Json::Num(self.group_count as f64)),
            (
                "qualify_per_group".into(),
                Json::Num(self.qualify_per_group as f64),
            ),
            (
                "points".into(),
                Json::Obj(vec![
                    ("win".into(), Json::Num(self.points.win as f64)),
                    ("draw".into(), Json::Num(self.points.draw as f64)),
                    ("loss".into(), Json::Num(self.points.loss as f64)),
                ]),
            ),
            ("groups".into(), groups_to_json(&self.groups)),
            (
                "matches".into(),
                Json::Arr(self.matches.iter().map(SeasonMatch::to_json).collect()),
            ),
            ("qualifiers".into(), teams_to_json(&self.qualifiers)),
            (
                "champion".into(),
                self.champion
                    .map(|team| Json::Num(team.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            (
                "international".into(),
                self.international
                    .map(|slot| slot.to_json())
                    .unwrap_or(Json::Null),
            ),
            ("active".into(), Json::Bool(self.active)),
            (
                "qualifies_to".into(),
                self.qualifies_to
                    .map(|id| Json::Num(id.0 as f64))
                    .unwrap_or(Json::Null),
            ),
            (
                "international_slots".into(),
                Json::Num(self.international_slots as f64),
            ),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        let id = CompetitionId(json_u32(json_field(j, "id")?)?);
        let name = json_str(json_field(j, "name")?)?.to_string();
        let kind = kind_from_name(json_str(json_field(j, "kind")?)?)?;
        let level = json_u8(json_field(j, "level")?)?;
        let legs = json_u8(json_field(j, "legs")?)?;
        let away_goals = json_bool(json_field(j, "away_goals")?)?;
        let third_place_match = json_bool(json_field(j, "third_place_match")?)?;
        let neutral_final = json_bool(json_field(j, "neutral_final")?)?;
        let group_count = json_u8(json_field(j, "group_count")?)?;
        let qualify_per_group = json_u8(json_field(j, "qualify_per_group")?)?;
        let points_json = json_field(j, "points")?;
        let points = CompetitionPoints {
            win: json_u8(json_field(points_json, "win")?)?,
            draw: json_u8(json_field(points_json, "draw")?)?,
            loss: json_u8(json_field(points_json, "loss")?)?,
        };
        let groups = groups_from_json(json_field(j, "groups")?)?;
        let matches: Vec<SeasonMatch> = json_array(json_field(j, "matches")?)?
            .iter()
            .map(SeasonMatch::from_json)
            .collect::<Result<_, _>>()?;
        let qualifiers = teams_from_json(json_field(j, "qualifiers")?)?;
        let champion_json = json_field(j, "champion")?;
        let champion = if champion_json.is_null() {
            None
        } else {
            Some(TeamId(json_u32(champion_json)?))
        };
        let international = match j.get("international") {
            Some(value) if !value.is_null() => Some(InternationalSlot::from_json(value)?),
            _ => None,
        };
        let active = match j.get("active") {
            Some(value) => json_bool(value)?,
            None => true,
        };
        let qualifies_to = match j.get("qualifies_to") {
            Some(value) if !value.is_null() => Some(CompetitionId(json_u32(value)?)),
            _ => None,
        };
        let international_slots = match j.get("international_slots") {
            Some(value) => json_u16(value)?,
            None => 0,
        };

        // Reconstrucción de tablas: se re-juegan los resultados de liga/grupos.
        let rules = points.rules();
        let mut tables: Vec<LeagueTable> = groups
            .iter()
            .map(|group| LeagueTable::new(group, &rules))
            .collect();
        for m in &matches {
            if m.phase == MatchPhase::League {
                if let Some(result) = m.result {
                    let group = m.group.unwrap_or(0) as usize;
                    let table = tables
                        .get_mut(group)
                        .ok_or_else(|| format!("grupo {group} inexistente en {id}"))?;
                    table.record(m.home, m.away, result.home_goals, result.away_goals)?;
                }
            }
        }

        // Reconstrucción de la llave: se re-juegan las series en orden.
        let mut knockout = None;
        if matches.iter().any(|m| m.phase != MatchPhase::League) {
            let seeded = if !qualifiers.is_empty() {
                qualifiers.clone()
            } else {
                groups.first().cloned().unwrap_or_default()
            };
            let mut bracket = KnockoutBracket::new(&seeded, legs, away_goals, third_place_match)?;
            let mut played_legs: Vec<&SeasonMatch> = matches
                .iter()
                .filter(|m| m.phase == MatchPhase::Knockout && m.result.is_some())
                .collect();
            played_legs.sort_by_key(|m| {
                (
                    m.bracket_round.unwrap_or(0),
                    m.tie.unwrap_or(0),
                    m.leg,
                )
            });
            for m in played_legs {
                let result = m.result.ok_or("partido de llave sin resultado")?;
                bracket.record_leg(
                    m.bracket_round.unwrap_or(0),
                    m.tie.unwrap_or(0),
                    result,
                )?;
            }
            for m in matches
                .iter()
                .filter(|m| m.phase == MatchPhase::ThirdPlace)
            {
                if let Some(result) = m.result {
                    bracket.record_third_place(result)?;
                }
            }
            knockout = Some(bracket);
        }

        Ok(Self {
            id,
            name,
            kind,
            international,
            active,
            level,
            legs,
            away_goals,
            third_place_match,
            neutral_final,
            group_count,
            qualify_per_group,
            points,
            groups,
            tables,
            knockout,
            matches,
            qualifiers,
            champion,
            qualifies_to,
            international_slots,
        })
    }
}

impl SeasonMatch {
    fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("round".into(), Json::Num(self.round as f64)),
            ("phase".into(), Json::Str(self.phase.name().into())),
            (
                "group".into(),
                self.group.map(|g| Json::Num(g as f64)).unwrap_or(Json::Null),
            ),
            (
                "bracket_round".into(),
                self.bracket_round
                    .map(|r| Json::Num(r as f64))
                    .unwrap_or(Json::Null),
            ),
            (
                "tie".into(),
                self.tie.map(|t| Json::Num(t as f64)).unwrap_or(Json::Null),
            ),
            ("leg".into(), Json::Num(self.leg as f64)),
            ("home".into(), Json::Num(self.home.0 as f64)),
            ("away".into(), Json::Num(self.away.0 as f64)),
            ("date".into(), date_to_json(self.date)),
            (
                "result".into(),
                self.result
                    .map(match_result_to_json)
                    .unwrap_or(Json::Null),
            ),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            round: json_u32(json_field(j, "round")?)?,
            phase: MatchPhase::from_name(json_str(json_field(j, "phase")?)?)?,
            group: json_opt_u8(json_field(j, "group")?)?,
            bracket_round: json_opt_usize(json_field(j, "bracket_round")?)?,
            tie: json_opt_usize(json_field(j, "tie")?)?,
            leg: json_u8(json_field(j, "leg")?)?,
            home: TeamId(json_u32(json_field(j, "home")?)?),
            away: TeamId(json_u32(json_field(j, "away")?)?),
            date: date_from_json(json_field(j, "date")?)?,
            result: match_result_opt_from_json(json_field(j, "result")?)?,
        })
    }
}

fn match_result_to_json(result: MatchResult) -> Json {
    Json::Obj(vec![
        ("home_goals".into(), Json::Num(result.home_goals as f64)),
        ("away_goals".into(), Json::Num(result.away_goals as f64)),
        (
            "home_penalties".into(),
            result
                .home_penalties
                .map(|p| Json::Num(p as f64))
                .unwrap_or(Json::Null),
        ),
        (
            "away_penalties".into(),
            result
                .away_penalties
                .map(|p| Json::Num(p as f64))
                .unwrap_or(Json::Null),
        ),
    ])
}

fn match_result_from_json(j: &Json) -> Result<MatchResult, String> {
    Ok(MatchResult {
        home_goals: json_u8(json_field(j, "home_goals")?)?,
        away_goals: json_u8(json_field(j, "away_goals")?)?,
        home_penalties: json_opt_u8(json_field(j, "home_penalties")?)?,
        away_penalties: json_opt_u8(json_field(j, "away_penalties")?)?,
    })
}

fn match_result_opt_from_json(j: &Json) -> Result<Option<MatchResult>, String> {
    if j.is_null() {
        Ok(None)
    } else {
        Ok(Some(match_result_from_json(j)?))
    }
}

fn kind_name(kind: CompetitionKind) -> &'static str {
    match kind {
        CompetitionKind::League => "League",
        CompetitionKind::Cup => "Cup",
        CompetitionKind::GroupsAndKnockout => "GroupsAndKnockout",
        CompetitionKind::SuperCup => "SuperCup",
        CompetitionKind::Friendly => "Friendly",
        CompetitionKind::Custom => "Custom",
    }
}

fn kind_from_name(name: &str) -> Result<CompetitionKind, String> {
    match name {
        "League" => Ok(CompetitionKind::League),
        "Cup" => Ok(CompetitionKind::Cup),
        "GroupsAndKnockout" => Ok(CompetitionKind::GroupsAndKnockout),
        "SuperCup" => Ok(CompetitionKind::SuperCup),
        "Friendly" => Ok(CompetitionKind::Friendly),
        "Custom" => Ok(CompetitionKind::Custom),
        other => Err(format!("tipo de competición desconocido '{other}'")),
    }
}

fn teams_to_json(teams: &[TeamId]) -> Json {
    Json::Arr(teams.iter().map(|team| Json::Num(team.0 as f64)).collect())
}

fn teams_from_json(j: &Json) -> Result<Vec<TeamId>, String> {
    json_array(j)?
        .iter()
        .map(|team| Ok(TeamId(json_u32(team)?)))
        .collect()
}

fn groups_to_json(groups: &[Vec<TeamId>]) -> Json {
    Json::Arr(groups.iter().map(|group| teams_to_json(group)).collect())
}

fn groups_from_json(j: &Json) -> Result<Vec<Vec<TeamId>>, String> {
    json_array(j)?.iter().map(teams_from_json).collect()
}

fn date_to_json(date: GameDate) -> Json {
    Json::Str(date.to_string())
}

fn date_from_json(j: &Json) -> Result<GameDate, String> {
    let text = json_str(j)?;
    let mut parts = text.split('-');
    let year = parts.next().and_then(|p| p.parse::<i32>().ok());
    let month = parts.next().and_then(|p| p.parse::<u8>().ok());
    let day = parts.next().and_then(|p| p.parse::<u8>().ok());
    match (year, month, day) {
        (Some(year), Some(month), Some(day)) => GameDate::from_ymd(year, month, day)
            .ok_or_else(|| format!("fecha inválida '{text}'")),
        _ => Err(format!("fecha inválida '{text}' (formato YYYY-MM-DD)")),
    }
}

fn window_to_json(window: InternationalWindow) -> Json {
    Json::Obj(vec![
        ("start".into(), date_to_json(window.start)),
        ("days".into(), Json::Num(window.days as f64)),
    ])
}

fn window_from_json(j: &Json) -> Result<InternationalWindow, String> {
    let start = date_from_json(json_field(j, "start")?)?;
    let days = json_u32(json_field(j, "days")?)?;
    if days == 0 {
        return Err("ventana internacional con 0 días".into());
    }
    Ok(InternationalWindow { start, days })
}

fn json_field<'a>(j: &'a Json, key: &str) -> Result<&'a Json, String> {
    j.get(key)
        .ok_or_else(|| format!("campo faltante: '{key}' en el JSON de temporada"))
}

fn json_array(j: &Json) -> Result<&[Json], String> {
    j.as_arr().ok_or_else(|| "se esperaba un array JSON".to_string())
}

fn json_str(j: &Json) -> Result<&str, String> {
    j.as_str()
        .ok_or_else(|| "se esperaba un string JSON".to_string())
}

fn json_bool(j: &Json) -> Result<bool, String> {
    j.as_bool()
        .ok_or_else(|| "se esperaba un booleano JSON".to_string())
}

fn json_num(j: &Json) -> Result<f64, String> {
    j.as_f64()
        .ok_or_else(|| "se esperaba un número JSON".to_string())
}

fn json_u8(j: &Json) -> Result<u8, String> {
    Ok(json_num(j)? as u8)
}

fn json_u16(j: &Json) -> Result<u16, String> {
    Ok(json_num(j)? as u16)
}

fn json_u32(j: &Json) -> Result<u32, String> {
    Ok(json_num(j)? as u32)
}

fn json_usize(j: &Json) -> Result<usize, String> {
    Ok(json_num(j)? as usize)
}

fn json_i32(j: &Json) -> Result<i32, String> {
    Ok(json_num(j)? as i32)
}

fn json_i64(j: &Json) -> Result<i64, String> {
    Ok(json_num(j)? as i64)
}

fn json_opt_u8(j: &Json) -> Result<Option<u8>, String> {
    if j.is_null() {
        Ok(None)
    } else {
        Ok(Some(json_u8(j)?))
    }
}

fn json_opt_usize(j: &Json) -> Result<Option<usize>, String> {
    if j.is_null() {
        Ok(None)
    } else {
        Ok(Some(json_usize(j)?))
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Equipos de la edición internacional guardada, si sirve como campo final.
///
/// Sólo vale la edición de la temporada anterior: es la que dejan las
/// eliminatorias recién jugadas. Una edición vieja (o de otra fase) se ignora y
/// la fase final juega con todas las selecciones inscriptas. Además filtra
/// equipos borrados, quita duplicados y exige al menos 2.
fn edition_teams(world: &World, competition: CompetitionId, year: i32) -> Option<Vec<TeamId>> {
    let edition = world.international.edition(competition)?;
    if edition.season != year - 1 {
        return None;
    }
    let teams: Vec<TeamId> = unique_teams(&edition.teams)
        .into_iter()
        .filter(|team| world.team(*team).is_some())
        .collect();
    (teams.len() >= 2).then_some(teams)
}

/// Próximo torneo final del ciclo después de `year` (Mundial o continental).
fn next_final_slot(cycle_seasons: u8, year: i32) -> Option<InternationalSlot> {
    let cycle = cycle_seasons.max(1);
    for step in 1..=cycle as i32 {
        let candidate = year + step;
        if InternationalSlot::WorldCup.active(candidate, cycle) {
            return Some(InternationalSlot::WorldCup);
        }
        if InternationalSlot::Continental.active(candidate, cycle) {
            return Some(InternationalSlot::Continental);
        }
    }
    None
}

/// Fase final a la que clasifican las eliminatorias de una confederación en
/// `year`, con su id en el mundo.
///
/// `None` si no hay torneo destino, si la fase final se juega en la misma
/// temporada (ciclos cortos: no tiene sentido jugar eliminatorias y final a la
/// vez) o si la confederación no tiene continental.
fn qualifier_target(
    world: &World,
    confederation: Confederation,
    year: i32,
) -> Option<(CompetitionId, InternationalSlot)> {
    let cycle = world.international.config.cycle_seasons;
    let slot = next_final_slot(cycle, year)?;
    if slot.active(year, cycle) {
        return None;
    }
    match slot {
        InternationalSlot::WorldCup => world
            .competition_by_name(WORLD_CUP_NAME)
            .map(|id| (id, slot)),
        InternationalSlot::Continental => world
            .competition_by_name(confederation.continental_cup_name())
            .map(|id| (id, slot)),
        _ => None,
    }
}

fn unique_teams(teams: &[TeamId]) -> Vec<TeamId> {
    let mut seen = BTreeSet::new();
    teams
        .iter()
        .copied()
        .filter(|team| seen.insert(*team))
        .collect()
}

/// Reparte equipos en grupos en serpentina (misma idea que
/// `CustomCompetitionSpec::build_groups`).
fn split_groups(teams: &[TeamId], group_count: u8) -> Vec<Vec<TeamId>> {
    let groups = group_count.max(1) as usize;
    let mut out: Vec<Vec<TeamId>> = vec![Vec::new(); groups];
    for (i, team) in teams.iter().enumerate() {
        let row = i / groups;
        let col = if row.is_multiple_of(2) {
            i % groups
        } else {
            groups - 1 - (i % groups)
        };
        out[col].push(*team);
    }
    out.retain(|group| !group.is_empty());
    out
}

fn push_unique(target: &mut Vec<TeamId>, teams: impl IntoIterator<Item = TeamId>) {
    for team in teams {
        if !target.contains(&team) {
            target.push(team);
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use rb_data::Team;

    // --- helpers ---------------------------------------------------------

    fn world_with_teams(count: u32) -> World {
        let mut world = World::empty();
        for i in 1..=count {
            world.add_team(Team::empty(TeamId(i)));
        }
        world
    }

    #[allow(clippy::too_many_arguments)]
    fn add_world_competition(
        world: &mut World,
        kind: CompetitionKind,
        teams: &[u32],
        legs: u8,
        groups: u8,
        qualify: u8,
        third_place: bool,
    ) -> CompetitionId {
        let id = world.alloc_competition_id();
        let mut competition = Competition::empty(id);
        competition.kind = kind;
        competition.teams = teams.iter().map(|t| TeamId(*t)).collect();
        competition.format.legs = legs;
        competition.format.group_count = groups;
        competition.format.qualify_per_group = qualify;
        competition.format.third_place_match = third_place;
        world.add_competition(competition)
    }

    /// Resultado determinista; en llaves siempre define ganador por penales
    /// para poder resolver series empatadas.
    fn test_result(m: &SeasonMatch) -> MatchResult {
        let home_goals = ((m.home.0 + m.round) % 3) as u8;
        let away_goals = ((m.away.0 + m.leg as u32) % 3) as u8;
        let mut result = MatchResult::new(home_goals, away_goals);
        if m.phase != MatchPhase::League {
            let (home_penalties, away_penalties) = if m.home.0 <= m.away.0 {
                (5, 4)
            } else {
                (4, 5)
            };
            result = result.with_penalties(home_penalties, away_penalties);
        }
        result
    }

    fn play_next(season: &mut Season) -> bool {
        let next = season.competitions.iter().find_map(|competition| {
            competition
                .matches
                .iter()
                .position(|m| m.result.is_none())
                .map(|index| (competition.id, index))
        });
        match next {
            Some((id, index)) => {
                let result = test_result(&season.competition(id).unwrap().matches[index]);
                season.record_result(id, index, result).unwrap();
                true
            }
            None => false,
        }
    }

    fn play_all(season: &mut Season) {
        let mut guard = 0;
        while play_next(season) {
            guard += 1;
            assert!(guard < 10_000, "la temporada no termina");
        }
        assert!(season.is_complete(), "la temporada quedó incompleta");
    }

    fn play_group_stage(season: &mut Season) {
        loop {
            let next = season.competitions.iter().find_map(|competition| {
                competition
                    .matches
                    .iter()
                    .position(|m| m.phase == MatchPhase::League && m.result.is_none())
                    .map(|index| (competition.id, index))
            });
            let Some((id, index)) = next else {
                break;
            };
            let result = test_result(&season.competition(id).unwrap().matches[index]);
            season.record_result(id, index, result).unwrap();
        }
    }

    fn assert_no_same_day_collisions(season: &Season) {
        let mut by_date: BTreeMap<GameDate, Vec<TeamId>> = BTreeMap::new();
        for competition in &season.competitions {
            for m in &competition.matches {
                by_date.entry(m.date).or_default().extend([m.home, m.away]);
            }
        }
        for (date, teams) in by_date {
            let mut unique = teams.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), teams.len(), "un equipo juega dos veces el {date}");
        }
    }

    // --- liga ------------------------------------------------------------

    #[test]
    fn full_league_season_has_champion_and_complete_table() {
        let mut world = world_with_teams(6);
        add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[1, 2, 3, 4, 5, 6],
            2,
            0,
            0,
            false,
        );
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        assert_eq!(season.match_count(), 30); // 6 equipos, ida y vuelta

        play_all(&mut season);

        let id = season.competitions[0].id;
        let champion = season.champion(id).expect("la liga debe tener campeón");
        let standings = season.standings(id, 0).unwrap();
        assert_eq!(standings.len(), 6);
        assert_eq!(standings[0].team, champion);
        assert!(standings.iter().all(|entry| entry.played == 10));
        assert_eq!(
            standings.iter().map(|entry| entry.played).sum::<u32>(),
            60 // cada partido suma 2 "jugados"
        );
    }

    #[test]
    fn two_leagues_do_not_share_players_on_the_same_day() {
        let mut world = world_with_teams(8);
        for _ in 0..2 {
            add_world_competition(
                &mut world,
                CompetitionKind::League,
                &[1, 2, 3, 4, 5, 6, 7, 8],
                1,
                0,
                0,
                false,
            );
        }
        let season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        assert_no_same_day_collisions(&season);

        let mut season = season;
        play_all(&mut season);
        assert_no_same_day_collisions(&season);
    }

    #[test]
    fn league_uses_custom_points_rules() {
        let mut world = world_with_teams(4);
        let id = add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[1, 2, 3, 4],
            1,
            0,
            0,
            false,
        );
        world.competition_mut(id).unwrap().rules = CompetitionRules {
            points_win: 2,
            points_draw: 1,
            points_loss: 0,
            ..CompetitionRules::default()
        };
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        let competition = season.competitions[0].id;
        season.record_score(competition, 0, 1, 0).unwrap();

        let winner = season.match_at(competition, 0).unwrap().home;
        let standings = season.standings(competition, 0).unwrap();
        let entry = standings.iter().find(|e| e.team == winner).unwrap();
        // Con victoria de 2 puntos (y 0 de derrota) el ganador tiene 2.
        assert_eq!(entry.points, 2);
    }

    // --- copa ------------------------------------------------------------

    #[test]
    fn full_cup_season_resolves_champion_and_third_place() {
        let mut world = world_with_teams(8);
        add_world_competition(
            &mut world,
            CompetitionKind::Cup,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            1,
            0,
            0,
            true,
        );
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        play_all(&mut season);

        let id = season.competitions[0].id;
        assert!(season.champion(id).is_some());
        assert_eq!(
            season.competitions[0]
                .matches
                .iter()
                .filter(|m| m.phase == MatchPhase::ThirdPlace)
                .count(),
            1
        );
        assert!(season.competitions[0].matches.iter().all(|m| m.result.is_some()));
    }

    #[test]
    fn cup_with_byes_and_two_legs_completes() {
        let mut world = world_with_teams(5);
        add_world_competition(
            &mut world,
            CompetitionKind::Cup,
            &[1, 2, 3, 4, 5],
            2,
            0,
            0,
            false,
        );
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        assert_no_same_day_collisions(&season);
        play_all(&mut season);

        let id = season.competitions[0].id;
        assert!(season.champion(id).is_some());
        assert_no_same_day_collisions(&season);
    }

    #[test]
    fn knockout_rejects_out_of_order_legs() {
        let mut world = world_with_teams(2);
        add_world_competition(
            &mut world,
            CompetitionKind::Cup,
            &[1, 2],
            2,
            0,
            0,
            false,
        );
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        let id = season.competitions[0].id;
        // El partido 1 es la vuelta: no se puede jugar antes que la ida.
        let err = season.record_result(id, 1, MatchResult::new(1, 0));
        assert!(err.is_err());
        season.record_result(id, 0, MatchResult::new(1, 0)).unwrap();
    }

    #[test]
    fn unresolved_knockout_tie_does_not_record_partial_state() {
        let mut world = world_with_teams(2);
        let cup = add_world_competition(
            &mut world,
            CompetitionKind::Cup,
            &[1, 2],
            1,
            0,
            0,
            false,
        );
        // Sin regla de goles de visitante, un empate exige penales.
        world.competition_mut(cup).unwrap().rules.away_goals = false;
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        let id = season.competitions[0].id;

        // Empate sin penales: la serie no se puede resolver.
        assert!(season
            .record_result(id, 0, MatchResult::new(1, 1))
            .is_err());
        assert!(season.match_at(id, 0).unwrap().result.is_none());
        assert!(season.competitions[0].knockout.as_ref().unwrap().rounds[0].ties[0]
            .legs
            .is_empty());

        // Con penales sí se resuelve.
        season
            .record_result(id, 0, MatchResult::new(1, 1).with_penalties(4, 3))
            .unwrap();
        assert!(season.champion(id).is_some());
    }

    // --- grupos + llave ---------------------------------------------------

    #[test]
    fn groups_then_knockout_advances_qualifiers() {
        let mut world = world_with_teams(8);
        add_world_competition(
            &mut world,
            CompetitionKind::GroupsAndKnockout,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            1,
            2,
            2,
            true,
        );
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        let id = season.competitions[0].id;
        assert_eq!(
            season.competitions[0]
                .matches
                .iter()
                .filter(|m| m.phase == MatchPhase::League)
                .count(),
            12 // 2 grupos de 4, una rueda
        );

        play_group_stage(&mut season);

        assert!(season.competitions[0].knockout.is_some());
        assert_eq!(season.qualifiers(id).len(), 4);
        // La llave arranca con dos semifinales.
        assert_eq!(season.competitions[0].knockout.as_ref().unwrap().rounds[0].ties.len(), 2);

        play_all(&mut season);
        assert!(season.is_complete());
        assert!(season.champion(id).is_some());
    }

    #[test]
    fn group_seeds_put_group_winners_first() {
        let mut world = world_with_teams(8);
        add_world_competition(
            &mut world,
            CompetitionKind::GroupsAndKnockout,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            1,
            2,
            1,
            false,
        );
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        play_group_stage(&mut season);
        let qualifiers = season.qualifiers(season.competitions[0].id);
        assert_eq!(qualifiers.len(), 2);
        // Cada clasificado es el primero de su grupo.
        for (group, table) in season.competitions[0].tables.iter().enumerate() {
            let leader = table.sorted()[0].team;
            assert_eq!(qualifiers[group], leader);
        }
    }

    // --- calendario y consultas ------------------------------------------

    #[test]
    fn calendar_is_monotonic_and_collision_free() {
        let mut world = world_with_teams(8);
        add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            2,
            0,
            0,
            false,
        );
        add_world_competition(
            &mut world,
            CompetitionKind::Cup,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            1,
            0,
            0,
            false,
        );
        let season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        assert_no_same_day_collisions(&season);

        for competition in &season.competitions {
            // Las rondas de liga/grupos no retroceden en el calendario.
            let mut last: Option<(u32, GameDate)> = None;
            for m in competition.matches.iter().filter(|m| m.phase == MatchPhase::League) {
                let date = m.date;
                if let Some((round, previous)) = last {
                    if m.round == round {
                        assert_eq!(date, previous, "una jornada debe jugarse el mismo día");
                    } else {
                        assert!(date > previous, "las jornadas deben avanzar en el tiempo");
                    }
                }
                last = Some((m.round, date));
            }
        }

        let (first, last) = season.date_range().unwrap();
        assert!(first <= last);
    }

    #[test]
    fn queries_return_next_match_and_team_schedule() {
        let mut world = world_with_teams(4);
        add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[1, 2, 3, 4],
            1,
            0,
            0,
            false,
        );
        let season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        let team = TeamId(1);
        let next = season.next_match(team).expect("hay próximo partido");
        assert!(next.involves(team));
        assert!(next.result.is_none());

        let matches = season.matches_of(team);
        assert_eq!(matches.len(), 3); // 4 equipos, una rueda
        assert!(matches.windows(2).all(|pair| pair[0].date <= pair[1].date));
        assert!(matches.iter().all(|m| m.involves(team)));
    }

    // --- cierre de temporada ---------------------------------------------

    #[test]
    fn season_end_reports_promotions_relegations_and_cup_slots() {
        let mut world = world_with_teams(8);
        let first = add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[1, 2, 3, 4],
            1,
            0,
            0,
            false,
        );
        world.competition_mut(first).unwrap().level = 1;
        let second = add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[5, 6, 7, 8],
            1,
            0,
            0,
            false,
        );
        world.competition_mut(second).unwrap().level = 2;
        add_world_competition(
            &mut world,
            CompetitionKind::Cup,
            &[1, 2, 3, 4],
            1,
            0,
            0,
            false,
        );

        let config = SeasonConfig {
            continental_slots: 2,
            relegation_slots: 1,
            promotion_slots: 1,
            ..SeasonConfig::default()
        };
        let mut season = Season::from_world(&world, 2026, config).unwrap();
        play_all(&mut season);
        let report = season.finish().unwrap();

        assert_eq!(report.champions.len(), 3);
        assert_eq!(report.relegated.len(), 1);
        assert_eq!(report.promoted.len(), 1);
        assert!(report.relegated.iter().all(|team| team.0 <= 4));
        assert!(report.promoted.iter().all(|team| (5..=8).contains(&team.0)));
        assert!(report.cup_qualifiers.len() >= 2);
        assert!(report.cup_qualifiers.len() <= 3); // 2 cupos + campeón de copa
    }

    #[test]
    fn finish_rejects_incomplete_season() {
        let mut world = world_with_teams(4);
        add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[1, 2, 3, 4],
            1,
            0,
            0,
            false,
        );
        let season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        assert!(season.finish().is_err());
    }

    // --- custom y JSON ----------------------------------------------------

    #[test]
    fn custom_competition_with_groups_works() {
        let spec = CustomCompetitionSpec {
            teams: (1..=8).map(TeamId).collect(),
            group_count: 2,
            qualify_per_group: 2,
            legs: 1,
            ..CustomCompetitionSpec::default()
        };
        let mut season = Season::new(2026, SeasonConfig::default());
        season.add_custom(&spec, CompetitionId(9)).unwrap();

        play_all(&mut season);
        assert!(season.is_complete());
        assert!(season.champion(CompetitionId(9)).is_some());
    }

    #[test]
    fn custom_competition_without_groups_is_a_league() {
        let spec = CustomCompetitionSpec {
            teams: (1..=4).map(TeamId).collect(),
            legs: 2,
            ..CustomCompetitionSpec::default()
        };
        let mut season = Season::new(2026, SeasonConfig::default());
        season.add_custom(&spec, CompetitionId(3)).unwrap();
        assert_eq!(season.match_count(), 12); // 4 equipos ida y vuelta
        play_all(&mut season);
        assert!(season.champion(CompetitionId(3)).is_some());
    }

    #[test]
    fn json_roundtrip_keeps_state() {
        let mut world = world_with_teams(8);
        add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[1, 2, 3, 4, 5, 6],
            2,
            0,
            0,
            false,
        );
        add_world_competition(
            &mut world,
            CompetitionKind::Cup,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            1,
            0,
            0,
            true,
        );
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();

        // A mitad de temporada: hay resultados jugados y partidos pendientes.
        for _ in 0..10 {
            assert!(play_next(&mut season));
        }
        let text = season.to_json().to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let back = Season::from_json(&parsed).unwrap();
        assert_eq!(season, back);

        // Temporada terminada: la llave también debe reconstruirse igual.
        play_all(&mut season);
        let text = season.to_json().to_string_compact();
        let parsed = rb_core::json::parse(&text).unwrap();
        let back = Season::from_json(&parsed).unwrap();
        assert_eq!(season, back);
    }

    #[test]
    fn construction_is_deterministic() {
        let mut world = world_with_teams(8);
        add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            2,
            0,
            0,
            false,
        );
        add_world_competition(
            &mut world,
            CompetitionKind::Cup,
            &[1, 2, 3, 4, 5, 6, 7, 8],
            1,
            0,
            0,
            false,
        );
        let a = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        let b = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn duplicate_competition_is_rejected() {
        let mut world = world_with_teams(4);
        let id = add_world_competition(
            &mut world,
            CompetitionKind::League,
            &[1, 2, 3, 4],
            1,
            0,
            0,
            false,
        );
        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        assert!(season.add_competition(&world, id).is_err());
    }

    // --- ciclo internacional (Fase 1) ------------------------------------

    use rb_data::international::{Confederation, InternationalSlot, QUALIFIERS_PREFIX};
    use rb_data::{PlayerId, Position};

    /// Mundo con selecciones nacionales (sin clubes).
    fn selections_world(names: &[&str]) -> World {
        let mut world = World::empty();
        for name in names {
            world.create_team(*name);
        }
        world
    }

    fn eight_selections() -> World {
        selections_world(&[
            "ARGENTINA", "BRAZIL", "URUGUAY", "CHILE", "SPAIN", "FRANCE", "ITALY", "GERMANY",
        ])
    }

    #[test]
    fn international_competitions_only_play_in_their_year() {
        let mut world = eight_selections();
        let report = world.ensure_international();
        let world_cup = report.world_cup.unwrap();
        let copa = *report
            .continental
            .get(&Confederation::Conmebol)
            .expect("Copa América");
        let euro = *report
            .continental
            .get(&Confederation::Uefa)
            .expect("Eurocopa");

        // 2026 % 4 == 2: Mundial.
        let season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        assert!(season.competition(world_cup).unwrap().active);
        assert!(!season.competition(copa).unwrap().active);
        assert!(!season.competition(euro).unwrap().active);
        assert!(!season.competition(world_cup).unwrap().matches.is_empty());
        assert!(season.competition(copa).unwrap().matches.is_empty());
        assert_eq!(
            season.competition(world_cup).unwrap().international,
            Some(InternationalSlot::WorldCup)
        );

        // 2027 % 4 == 3: eliminatorias (todavía no hay torneo) y descansan.
        let season_2027 = Season::from_world(&world, 2027, SeasonConfig::default()).unwrap();
        assert!(!season_2027.competition(world_cup).unwrap().active);
        assert!(!season_2027.competition(copa).unwrap().active);
        for id in [world_cup, copa, euro] {
            assert_eq!(
                season.competition_index(id),
                season_2027.competition_index(id),
                "la competición {id} cambió de índice"
            );
        }
        // Una competición inactiva no impide cerrar la temporada.
        assert!(season_2027.competitions.iter().all(|c| c.is_complete()));

        // 2028 % 4 == 0: continentales.
        let season_2028 = Season::from_world(&world, 2028, SeasonConfig::default()).unwrap();
        assert!(!season_2028.competition(world_cup).unwrap().active);
        assert!(season_2028.competition(copa).unwrap().active);
        assert!(season_2028.competition(euro).unwrap().active);
        assert!(!season_2028.competition(copa).unwrap().matches.is_empty());
    }

    #[test]
    fn international_season_is_idempotent() {
        let mut world = eight_selections();
        world.ensure_international();
        let calendar = world.international.calendar.clone();
        let snapshot = world.to_json().to_string_pretty();

        world.ensure_international();
        assert_eq!(world.international.calendar, calendar);
        assert_eq!(
            world.to_json().to_string_pretty(),
            snapshot,
            "ensure_international no duplica competiciones ni cambia ids"
        );

        let a = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        let b = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        assert_eq!(a, b, "el calendario internacional es determinista");
    }

    /// Mundo chico con clubes y selecciones para probar ventanas.
    ///
    /// Devuelve el mundo, la liga de clubes y el jugador convocado por
    /// Argentina (que pertenece al primer club).
    fn window_world() -> (World, CompetitionId, PlayerId) {
        use rb_data::import::generate_player;

        let mut world = World::empty();
        let clubs: Vec<TeamId> = ["Club Uno", "Club Dos", "Club Tres", "Club Cuatro"]
            .iter()
            .map(|name| world.create_team(*name))
            .collect();
        for name in ["Argentina", "Brasil", "Uruguay", "Chile"] {
            world.create_team(name);
        }
        let mut player = generate_player(clubs[0], Position::Cmf, 8, "Convocado");
        player.nationality = "Argentina".into();
        let called_up = world.add_player(player);

        let league = world.alloc_competition_id();
        let mut competition = Competition::empty(league);
        competition.kind = CompetitionKind::League;
        competition.teams = clubs;
        competition.format.legs = 1;
        world.add_competition(competition);

        world.ensure_international();
        let selection = rb_data::international::national_teams(&world)
            .into_iter()
            .find(|national| national.country.name == "Argentina")
            .unwrap()
            .team;
        world.call_up(selection, called_up).unwrap();
        (world, league, called_up)
    }

    /// Un jugador no puede aparecer dos veces el mismo día (club + selección).
    fn assert_no_player_collisions(season: &Season, world: &World) {
        let mut by_date: BTreeMap<GameDate, Vec<PlayerId>> = BTreeMap::new();
        for competition in &season.competitions {
            for m in &competition.matches {
                let mut squad = world.match_squad(m.home);
                squad.extend(world.match_squad(m.away));
                by_date.entry(m.date).or_default().extend(squad);
            }
        }
        for (date, players) in by_date {
            let unique: BTreeSet<PlayerId> = players.iter().copied().collect();
            assert_eq!(
                unique.len(),
                players.len(),
                "un convocado juega dos veces el {date}"
            );
        }
    }

    #[test]
    fn international_window_has_no_player_collisions() {
        let (world, league, called_up) = window_world();
        // Ocho ventanas mensuales: alcanzan para grupos y llave del Mundial.
        let windows: Vec<InternationalWindow> = (0..8)
            .map(|month| {
                InternationalWindow::new(GameDate::new(2026, 9, 1).add_days(month * 30), 7)
            })
            .collect();
        let config = SeasonConfig {
            international_windows: windows.clone(),
            ..SeasonConfig::default()
        };
        let mut season = Season::from_world(&world, 2026, config).unwrap();
        assert_no_player_collisions(&season, &world);

        // Los partidos de clubes se corren fuera de las ventanas y los de
        // selecciones se juegan adentro.
        for competition in &season.competitions {
            for m in &competition.matches {
                let in_window = windows.iter().any(|window| window.contains(m.date));
                if competition.international.is_some() {
                    assert!(in_window, "partido de selección fuera de ventana: {}", m.date);
                } else {
                    assert!(!in_window, "partido de club dentro de ventana: {}", m.date);
                }
            }
        }

        // Al jugar la llave se siguen respetando las ventanas y el convocado.
        play_all(&mut season);
        assert_no_player_collisions(&season, &world);
        let called_up_club = world.player(called_up).unwrap().team.unwrap();
        assert!(world
            .international
            .squads
            .values()
            .any(|squad| squad.contains(called_up)));
        // El club del convocado jugó su liga completa.
        let club_matches = season
            .competition(league)
            .unwrap()
            .matches
            .iter()
            .filter(|m| m.involves(called_up_club))
            .count();
        assert_eq!(club_matches, 3, "4 clubes, una rueda");
    }

    #[test]
    fn json_roundtrip_keeps_international_calendar() {
        let mut world = eight_selections();
        world.ensure_international();
        let windows = vec![
            InternationalWindow::new(GameDate::new(2026, 9, 1), 7),
            InternationalWindow::new(GameDate::new(2026, 10, 1), 5),
        ];

        // Temporada sin torneos activos: las competiciones quedan inactivas.
        let inactive = Season::from_world(
            &world,
            2027,
            SeasonConfig {
                international_windows: windows.clone(),
                ..SeasonConfig::default()
            },
        )
        .unwrap();
        let text = inactive.to_json().to_string_pretty();
        let back = Season::from_json(&rb_core::json::parse(&text).unwrap()).unwrap();
        assert_eq!(inactive, back);
        assert_eq!(back.config.international_windows, windows);
        assert!(back.competitions.iter().any(|c| !c.active));

        // Temporada activa a medio jugar.
        let mut active = Season::from_world(
            &world,
            2026,
            SeasonConfig {
                international_windows: windows,
                ..SeasonConfig::default()
            },
        )
        .unwrap();
        for _ in 0..5 {
            assert!(play_next(&mut active));
        }
        let back = Season::from_json(&active.to_json()).unwrap();
        assert_eq!(active, back);

        // Un guardado viejo (sin los campos nuevos) carga con los defaults.
        let mut json = active.to_json();
        strip_keys(&mut json, &["active", "international", "international_windows"]);
        let old = Season::from_json(&json).unwrap();
        assert!(old.config.international_windows.is_empty());
        assert!(old.competitions.iter().all(|c| c.active && c.international.is_none()));
    }

    fn strip_keys(json: &mut Json, keys: &[&str]) {
        match json {
            Json::Obj(fields) => {
                fields.retain(|(key, _)| !keys.contains(&key.as_str()));
                for (_, value) in fields.iter_mut() {
                    strip_keys(value, keys);
                }
            }
            Json::Arr(items) => {
                for item in items {
                    strip_keys(item, keys);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn eight_selections_play_everyone_and_report_the_edition() {
        let mut world = eight_selections();
        world.ensure_international();
        let world_cup = world.competition_by_name("Mundial").unwrap();
        assert!(
            world
                .competitions
                .values()
                .all(|competition| !competition.name.starts_with(QUALIFIERS_PREFIX)),
            "la Fase 1 no crea eliminatorias"
        );

        let mut season = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        play_all(&mut season);
        let champion = season.champion(world_cup).expect("el Mundial tiene campeón");

        // Con 8 selecciones todas juegan (grupos de 4 + llave de 4).
        let mut played: BTreeSet<TeamId> = BTreeSet::new();
        for m in &season.competition(world_cup).unwrap().matches {
            played.insert(m.home);
            played.insert(m.away);
        }
        assert_eq!(played.len(), 8, "con 8 selecciones juegan todas");

        let report = season.finish().unwrap();
        let qualified = report
            .qualified
            .get(&world_cup)
            .expect("el Mundial figura en el reporte");
        assert_eq!(qualified.len(), 8);
        assert_eq!(
            report
                .champions
                .iter()
                .find(|entry| entry.competition == world_cup)
                .map(|entry| entry.team),
            Some(champion)
        );

        apply_international_changes(&mut world, &report);
        let edition = world.international.edition(world_cup).unwrap();
        assert_eq!(edition.season, season.year);
        assert_eq!(edition.teams, *qualified);
        assert_eq!(edition.champion, Some(champion));
        assert!(world.validate().is_empty(), "{:?}", world.validate());
    }

    // --- eliminatorias y fase final (Fase 3) ---------------------------------

    /// 10 sudamericanas (más que sus 4 cupos) y 8 europeas (entran todas).
    fn many_selections_world() -> World {
        selections_world(&[
            "ARGENTINA",
            "BRAZIL",
            "URUGUAY",
            "CHILE",
            "PERU",
            "BOLIVIA",
            "ECUADOR",
            "COLOMBIA",
            "VENEZUELA",
            "PARAGUAY",
            "SPAIN",
            "FRANCE",
            "ITALY",
            "GERMANY",
            "PORTUGAL",
            "ENGLAND",
            "NETHERLANDS",
            "BELGIUM",
        ])
    }

    fn sorted(mut teams: Vec<TeamId>) -> Vec<TeamId> {
        teams.sort();
        teams.dedup();
        teams
    }

    #[test]
    fn world_cup_qualifiers_classify_the_configured_slots() {
        let mut world = many_selections_world();
        world.ensure_international();
        let world_cup = world.competition_by_name("Mundial").unwrap();
        let qualifier = world.competition_by_name("Eliminatorias CONMEBOL").unwrap();

        // 2029 % 4 == 1: eliminatorias al Mundial.
        let mut season = Season::from_world(&world, 2029, SeasonConfig::default()).unwrap();
        {
            let entry = season.competition(qualifier).expect("eliminatoria en temporada");
            assert!(entry.active);
            assert_eq!(entry.qualifies_to, Some(world_cup));
            assert_eq!(entry.international_slots, 4);
            // La fase final descansa en el año de eliminatorias.
            assert!(!season.competition(world_cup).unwrap().active);
        }

        play_all(&mut season);
        let expected: Vec<TeamId> = season
            .standings(qualifier, 0)
            .unwrap()
            .iter()
            .take(4)
            .map(|entry| entry.team)
            .collect();
        let report = season.finish().unwrap();
        let qualified = report
            .qualified
            .get(&world_cup)
            .expect("el Mundial recibe clasificados")
            .clone();
        assert_eq!(
            qualified.len(),
            12,
            "4 sudamericanos clasificados + 8 europeos que entran todos"
        );
        for team in &expected {
            assert!(qualified.contains(team), "{team} clasificó");
        }
        // Una eliminatoria no reparte título.
        assert!(!report
            .champions
            .iter()
            .any(|champion| champion.competition == qualifier));

        // La carrera aplica el reporte al cerrar la temporada de eliminatorias.
        apply_international_changes(&mut world, &report);
        assert_eq!(
            world.international.edition(world_cup).unwrap().teams,
            qualified
        );
        // La temporada del Mundial usa sólo a los clasificados.
        let mut season_2030 = Season::from_world(&world, 2030, SeasonConfig::default()).unwrap();
        let cup = season_2030.competition(world_cup).unwrap();
        assert!(cup.active);
        let teams: Vec<TeamId> = cup.groups.iter().flatten().copied().collect();
        assert_eq!(sorted(teams), sorted(qualified.clone()));
        play_all(&mut season_2030);
        let report_2030 = season_2030.finish().unwrap();
        assert!(report_2030
            .champions
            .iter()
            .any(|champion| champion.competition == world_cup));
    }

    #[test]
    fn continental_qualifiers_feed_the_continental_cup() {
        let mut world = many_selections_world();
        world
            .international
            .config
            .continental_slots
            .insert(Confederation::Conmebol, 4);
        world.ensure_international();
        let copa = world.competition_by_name("Copa América").unwrap();
        let qualifier = world.competition_by_name("Eliminatorias CONMEBOL").unwrap();

        // 2027 % 4 == 3: eliminatorias al continental.
        let mut season = Season::from_world(&world, 2027, SeasonConfig::default()).unwrap();
        {
            let entry = season.competition(qualifier).unwrap();
            assert!(entry.active);
            assert_eq!(entry.qualifies_to, Some(copa));
            assert_eq!(entry.international_slots, 4);
        }
        play_all(&mut season);
        let expected: Vec<TeamId> = season
            .standings(qualifier, 0)
            .unwrap()
            .iter()
            .take(4)
            .map(|entry| entry.team)
            .collect();
        let report = season.finish().unwrap();
        let qualified = report
            .qualified
            .get(&copa)
            .expect("la Copa recibe clasificados")
            .clone();
        assert_eq!(qualified.len(), 4);
        for team in expected {
            assert!(qualified.contains(&team));
        }

        apply_international_changes(&mut world, &report);
        let season_2028 = Season::from_world(&world, 2028, SeasonConfig::default()).unwrap();        let copa_season = season_2028.competition(copa).unwrap();
        assert!(copa_season.active);
        let teams: Vec<TeamId> = copa_season.groups.iter().flatten().copied().collect();
        assert_eq!(sorted(teams), sorted(qualified));
    }

    #[test]
    fn eight_selections_have_no_qualifiers_and_play_the_world_cup() {
        let mut world = eight_selections();
        world.ensure_international();
        assert!(world.competition_by_name("Eliminatorias CONMEBOL").is_none());

        // Año de eliminatorias: no hay eliminatorias que jugar.
        let season = Season::from_world(&world, 2029, SeasonConfig::default()).unwrap();
        assert!(season
            .competitions
            .iter()
            .all(|competition| competition.international != Some(InternationalSlot::Qualifiers)));

        // Año de Mundial: juegan las 8.
        let season_2026 = Season::from_world(&world, 2026, SeasonConfig::default()).unwrap();
        let world_cup = world.competition_by_name("Mundial").unwrap();
        let teams: Vec<TeamId> = season_2026
            .competition(world_cup)
            .unwrap()
            .groups
            .iter()
            .flatten()
            .copied()
            .collect();
        assert_eq!(sorted(teams).len(), 8);
    }

    #[test]
    fn qualifier_season_is_deterministic_and_roundtrips_json() {
        let mut world = many_selections_world();
        world.ensure_international();

        let a = Season::from_world(&world, 2029, SeasonConfig::default()).unwrap();
        let b = Season::from_world(&world, 2029, SeasonConfig::default()).unwrap();
        assert_eq!(a, b, "el calendario con eliminatorias es determinista");
        let back = Season::from_json(&a.to_json()).unwrap();
        assert_eq!(a, back, "las eliminatorias sobreviven al JSON");

        let mut a = a;
        let mut b = b;
        play_all(&mut a);
        play_all(&mut b);
        assert_eq!(a.finish().unwrap(), b.finish().unwrap());
        let back = Season::from_json(&a.to_json()).unwrap();
        assert_eq!(a, back, "la temporada jugada sobrevive al JSON");
    }
}
