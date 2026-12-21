//! Ciclo de vida de los jugadores en el modo carrera.
//!
//! Cubre las tres piezas que cambian una plantilla temporada a temporada:
//!
//! 1. **Desarrollo**: curva por edad (crecimiento hasta el pico de 24-28,
//!    meseta y declive) limitada por el potencial de cada jugador y afectada
//!    por los minutos jugados y la calidad del club.
//! 2. **Retiro**: probabilidad creciente con la edad y el declive, con una
//!    edad límite obligatoria. El jugador sale del plantel y del mundo; queda
//!    el registro histórico en el reporte y en el archivo de la carrera.
//! 3. **Cantera**: cada club genera juveniles todos los años de forma
//!    determinista (semilla por temporada y club) con calidad sesgada hacia
//!    lo normal. Los que hacen falta se promueven al primer equipo y ocupan
//!    los lugares de los retirados.
//!
//! Todo es determinista y sin dependencias externas: mismo mundo, mismas
//! semillas y misma configuración producen exactamente el mismo resultado.

use std::collections::{BTreeMap, BTreeSet};

use rb_core::json::Json;
use rb_core::rng::Rng;

use crate::jsonable::Jsonable;
use crate::model::{Attributes, Player, PlayerId, Position, Team, TeamId};
use crate::world::World;

// ---------------------------------------------------------------------------
// Curva de desarrollo
// ---------------------------------------------------------------------------

/// Edad en la que arranca el pico de rendimiento.
pub const PEAK_START: u8 = 24;
/// Edad en la que termina el pico.
pub const PEAK_END: u8 = 28;
/// Edad límite: a partir de acá el retiro es obligatorio.
pub const MAX_AGE: u8 = 38;
/// Edad mínima para que el retiro empiece a ser posible.
pub const RETIREMENT_AGE: u8 = 30;
/// Cantidad de juveniles que genera cada club por temporada.
pub const YOUTH_PER_CLUB: u8 = 2;
/// Tope de juveniles generados por club y temporada (cuando falta plantel).
pub const MAX_YOUTH: u8 = 4;
/// Mínimo de jugadores que la cantera intenta dejar en cada club.
pub const MIN_SQUAD: u8 = 11;
/// Tamaño máximo de plantel que respeta la cantera (el tope de PES era 32).
pub const MAX_SQUAD: u16 = crate::model::DEFAULT_MAX_SQUAD;
/// Registro de retiros que guarda la carrera.
pub const ARCHIVE_LIMIT: u16 = 200;

/// Curva etaria del desarrollo. El pico es una meseta y después el nivel cae.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DevelopmentCurve {
    pub peak_start: u8,
    pub peak_end: u8,
    pub max_age: u8,
}

crate::impl_json_struct!(DevelopmentCurve {
    peak_start,
    peak_end,
    max_age,
});

impl Default for DevelopmentCurve {
    fn default() -> Self {
        Self {
            peak_start: PEAK_START,
            peak_end: PEAK_END,
            max_age: MAX_AGE,
        }
    }
}

/// Etapa de la carrera de un jugador según su edad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CareerPhase {
    /// Todavía crece (hasta antes del pico).
    Growth,
    /// Pico de rendimiento: meseta alta.
    Prime,
    /// Meseta posterior al pico antes del declive.
    Plateau,
    /// Declive físico.
    Decline,
    /// Edad límite: se retira.
    Retirement,
}

impl CareerPhase {
    pub fn label(self) -> &'static str {
        match self {
            CareerPhase::Growth => "crecimiento",
            CareerPhase::Prime => "pico",
            CareerPhase::Plateau => "meseta",
            CareerPhase::Decline => "declive",
            CareerPhase::Retirement => "retiro",
        }
    }
}

impl DevelopmentCurve {
    pub fn standard() -> Self {
        Self::default()
    }

    pub fn phase(&self, age: u8) -> CareerPhase {
        if age >= self.max_age {
            CareerPhase::Retirement
        } else if age < self.peak_start {
            CareerPhase::Growth
        } else if age <= self.peak_end {
            CareerPhase::Prime
        } else if age <= self.peak_end.saturating_add(2) {
            CareerPhase::Plateau
        } else {
            CareerPhase::Decline
        }
    }

    /// Multiplicador de desarrollo en por mil.
    ///
    /// Positivo = gana atributos, 0 = meseta, negativo = pierde. Cuanto más
    /// joven, más rápido crece; cuanto más viejo, más rápido declina.
    pub fn age_factor(&self, age: u8) -> i32 {
        match self.phase(age) {
            CareerPhase::Growth => {
                if age <= 17 {
                    120
                } else if age <= 20 {
                    110
                } else {
                    85
                }
            }
            CareerPhase::Prime => 40,
            CareerPhase::Plateau => 0,
            CareerPhase::Decline => {
                if age <= self.peak_end.saturating_add(5) {
                    -50
                } else if age.saturating_add(3) <= self.max_age {
                    -90
                } else {
                    -130
                }
            }
            CareerPhase::Retirement => -160,
        }
    }
}

/// Ganancia o pérdida de nivel de un jugador en una temporada.
///
/// - `minutes`: fracción de partidos jugados (0..1).
/// - `club_reputation`: reputación del club (0..99).
///
/// El resultado se acota a `-6..=4` y el crecimiento nunca pasa el potencial:
/// un jugador que ya llegó a su techo no mejora más (aunque sí puede declinar).
pub fn development_delta(
    age: u8,
    overall: u8,
    potential: u8,
    minutes: f32,
    club_reputation: u8,
    curve: &DevelopmentCurve,
) -> i32 {
    let headroom = potential.saturating_sub(overall) as i32;
    let age_factor = curve.age_factor(age);
    // Jugar suma hasta el doble que no jugar.
    let minutes_factor = 60 + (minutes.clamp(0.0, 1.0) * 60.0) as i32;
    // Un club mejor entrena mejor: 70% a 120%.
    let club_factor = 70 + club_reputation.min(99) as i32 * 50 / 99;
    let quality = (minutes_factor * club_factor / 100).clamp(30, 145);

    if age_factor >= 0 {
        let raw = headroom * age_factor * quality / 10_000;
        // En el pico el margen de mejora es menor que en la juventud.
        let cap = 1 + (age_factor / 40).clamp(0, 3);
        raw.clamp(0, cap)
    } else {
        // El declive no depende del techo: también baja a los que llegaron.
        let age_penalty = age.saturating_sub(curve.peak_end) as i32 / 2;
        let raw = ((-age_factor) / 20 + age_penalty) * quality / 100;
        -raw.clamp(0, 6)
    }
}

/// Probabilidad de retiro al final de la temporada.
///
/// Es 0 antes de [`RETIREMENT_AGE`], sube con la edad y con el declive (un
/// jugador flojo para su edad se retira más) y es 1 en la edad límite.
pub fn retirement_probability(
    age: u8,
    overall: u8,
    potential: u8,
    curve: &DevelopmentCurve,
) -> f32 {
    if age >= curve.max_age {
        return 1.0;
    }
    if age < RETIREMENT_AGE {
        return 0.0;
    }
    let base = match age {
        30 => 0.01,
        31 => 0.03,
        32 => 0.06,
        33 => 0.10,
        34 => 0.16,
        35 => 0.25,
        36 => 0.38,
        _ => 0.52,
    };
    let decline = age.saturating_sub(curve.peak_end) as f32 * 0.01;
    let quality = overall as f32 / 100.0;
    let weak = (0.6 - quality).max(0.0);
    let headroom = potential.saturating_sub(overall) as f32 / 100.0;
    (base + decline + weak * 0.08 + headroom * 0.05).clamp(0.0, 1.0)
}

/// Tira el dado de retiro. En la edad límite siempre se retira.
pub fn should_retire(
    rng: &mut Rng,
    age: u8,
    overall: u8,
    potential: u8,
    curve: &DevelopmentCurve,
) -> bool {
    rng.chance(retirement_probability(age, overall, potential, curve))
}

// ---------------------------------------------------------------------------
// Potencial por jugador
// ---------------------------------------------------------------------------

/// Techo de nivel de cada jugador.
///
/// El potencial no se guarda en [`Player`] para no romper el modelo del mundo
/// (que comparten el editor y el motor de partido): vive en este libro que la
/// carrera guarda a lado del mundo. Se deriva una sola vez de forma
/// determinista y después se mantiene estable entre temporadas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PotentialBook {
    ceilings: BTreeMap<PlayerId, u8>,
}

impl PotentialBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, player: PlayerId) -> Option<u8> {
        self.ceilings.get(&player).copied()
    }

    pub fn set(&mut self, player: PlayerId, potential: u8) {
        self.ceilings.insert(player, potential.clamp(1, 99));
    }

    pub fn contains(&self, player: PlayerId) -> bool {
        self.ceilings.contains_key(&player)
    }

    pub fn len(&self) -> usize {
        self.ceilings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ceilings.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (PlayerId, u8)> + '_ {
        self.ceilings.iter().map(|(player, ceiling)| (*player, *ceiling))
    }

    /// Deriva y registra el techo de todos los jugadores que falten.
    /// Devuelve cuántos agregó.
    pub fn ensure(&mut self, world: &World, seed: u64) -> usize {
        let mut added = 0;
        for (id, player) in &world.players {
            if self.ceilings.contains_key(id) {
                continue;
            }
            self.ceilings.insert(*id, derive_potential(player, seed));
            added += 1;
        }
        added
    }

    /// Olvida jugadores que ya no existen en el mundo (retirados o borrados).
    pub fn retain_world(&mut self, world: &World) {
        self.ceilings
            .retain(|player, _| world.players.contains_key(player));
    }
}

impl Jsonable for PotentialBook {
    fn to_json(&self) -> Json {
        Json::Obj(
            self.ceilings
                .iter()
                .map(|(player, ceiling)| (player.0.to_string(), Json::Num(*ceiling as f64)))
                .collect(),
        )
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        let fields = j
            .as_obj()
            .ok_or_else(|| "el libro de potenciales no es un objeto JSON".to_string())?;
        let mut book = Self::new();
        for (key, value) in fields {
            let player: u32 = key
                .parse()
                .map_err(|_| format!("id de jugador inválido en potenciales: {key}"))?;
            let ceiling = value
                .as_f64()
                .ok_or_else(|| format!("potencial inválido para el jugador {key}"))?;
            book.set(PlayerId(player), ceiling as u8);
        }
        Ok(book)
    }
}

/// Potencial determinista de un jugador.
///
/// Los jóvenes tienen más margen; los veteranos ya están cerca de su techo.
/// La semilla hace que dos jugadores iguales no compartan destino.
pub fn derive_potential(player: &Player, seed: u64) -> u8 {
    let overall = player.overall() as i32;
    // Agrupación deliberada: A11CE_2017 se lee como mnemónico.
    #[allow(clippy::unusual_byte_groupings)]
    let mut rng = Rng::from_parts(seed, player.id.0 as u64 ^ 0xA11CE_2017);
    let room = match player.age {
        0..=17 => 20,
        18..=20 => 16,
        21..=23 => 12,
        24..=26 => 8,
        27..=29 => 5,
        30..=32 => 2,
        _ => 1,
    };
    (overall + rng.range_u32(0, room) as i32).clamp(overall, 99) as u8
}

// ---------------------------------------------------------------------------
// Configuración
// ---------------------------------------------------------------------------

/// Parámetros del ciclo de vida. La carrera los guarda con su partida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LifecycleConfig {
    pub curve: DevelopmentCurve,
    /// Juveniles que genera cada club por temporada.
    pub youth_per_club: u8,
    /// Tope de juveniles por club cuando hay que rearmar el plantel.
    pub max_youth: u8,
    /// Mínimo de jugadores por club que persigue la cantera.
    pub min_squad: u8,
    /// Tamaño máximo de plantel.
    pub max_squad: u16,
    /// Cuántos retiros guarda el archivo histórico.
    pub archive_limit: u16,
}

crate::impl_json_struct!(LifecycleConfig {
    curve,
    youth_per_club,
    max_youth,
    min_squad,
    max_squad,
    archive_limit,
});

impl Default for LifecycleConfig {
    fn default() -> Self {
        Self {
            curve: DevelopmentCurve::default(),
            youth_per_club: YOUTH_PER_CLUB,
            max_youth: MAX_YOUTH,
            min_squad: MIN_SQUAD,
            max_squad: MAX_SQUAD,
            archive_limit: ARCHIVE_LIMIT,
        }
    }
}

impl LifecycleConfig {
    pub fn standard() -> Self {
        Self::default()
    }
}

// ---------------------------------------------------------------------------
// Registros del reporte
// ---------------------------------------------------------------------------

/// Un jugador que se retiró al cerrar la temporada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetirementRecord {
    pub season: i32,
    pub player: PlayerId,
    pub name: String,
    pub age: u8,
    pub team: Option<TeamId>,
    pub overall: u8,
}

crate::impl_json_struct!(RetirementRecord {
    season,
    player,
    name,
    age,
    team,
    overall,
});

impl RetirementRecord {
    pub fn label(&self) -> String {
        format!(
            "{} · {} años · nivel {} · {}",
            self.name,
            self.age,
            self.overall,
            match self.team {
                Some(team) => format!("equipo {}", team.0),
                None => "sin club".to_string(),
            }
        )
    }
}

/// Cambio de nivel de un jugador en la temporada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevelopmentRecord {
    pub player: PlayerId,
    pub name: String,
    pub team: Option<TeamId>,
    pub age: u8,
    pub before: u8,
    pub after: u8,
    pub potential: u8,
}

crate::impl_json_struct!(DevelopmentRecord {
    player,
    name,
    team,
    age,
    before,
    after,
    potential,
});

impl DevelopmentRecord {
    pub fn delta(&self) -> i32 {
        self.after as i32 - self.before as i32
    }

    pub fn label(&self) -> String {
        format!(
            "{} ({} años): {} → {} (techo {})",
            self.name, self.age, self.before, self.after, self.potential
        )
    }
}

/// Calidad relativa de un juvenil. La mayoría son normales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum YouthTier {
    Normal,
    Good,
    Exceptional,
}

crate::impl_json_enum!(YouthTier { Normal, Good, Exceptional });

impl YouthTier {
    pub fn label(self) -> &'static str {
        match self {
            YouthTier::Normal => "normal",
            YouthTier::Good => "bueno",
            YouthTier::Exceptional => "excepcional",
        }
    }

    /// Nivel base al aparecer en la cantera.
    pub fn base_overall(self) -> u8 {
        match self {
            YouthTier::Normal => 46,
            YouthTier::Good => 58,
            YouthTier::Exceptional => 70,
        }
    }

    /// Margen extra de potencial que trae la calidad del juvenil.
    fn potential_bonus(self, rng: &mut Rng) -> u32 {
        match self {
            YouthTier::Normal => rng.range_u32(6, 14),
            YouthTier::Good => rng.range_u32(12, 22),
            YouthTier::Exceptional => rng.range_u32(20, 30),
        }
    }
}

/// Un juvenil generado por la cantera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouthProspect {
    /// Ficha completa. Mientras no se promueva conserva `id = 0`.
    pub player: Player,
    pub potential: u8,
    pub tier: YouthTier,
    pub promoted: bool,
}

crate::impl_json_struct!(YouthProspect {
    player,
    potential,
    tier,
    promoted,
});

impl YouthProspect {
    pub fn name(&self) -> &str {
        &self.player.name
    }

    pub fn overall(&self) -> u8 {
        self.player.overall()
    }

    pub fn label(&self) -> String {
        format!(
            "{} · {} · {} años · {} → {} · {}",
            self.player.name,
            self.player.position.short(),
            self.player.age,
            self.player.overall(),
            self.potential,
            if self.promoted {
                "promovido"
            } else {
                "sigue en cantera"
            }
        )
    }
}

/// Camada anual de juveniles de un club.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YouthIntake {
    pub team: TeamId,
    pub season: i32,
    pub prospects: Vec<YouthProspect>,
}

crate::impl_json_struct!(YouthIntake {
    team,
    season,
    prospects,
});

impl YouthIntake {
    pub fn promoted_count(&self) -> usize {
        self.prospects.iter().filter(|prospect| prospect.promoted).count()
    }

    pub fn exceptional_count(&self) -> usize {
        self.prospects
            .iter()
            .filter(|prospect| prospect.tier == YouthTier::Exceptional)
            .count()
    }

    pub fn average_overall(&self) -> u8 {
        if self.prospects.is_empty() {
            return 0;
        }
        let total: u32 = self.prospects.iter().map(|p| p.overall() as u32).sum();
        (total / self.prospects.len() as u32) as u8
    }

    pub fn summary(&self) -> String {
        format!(
            "Cantera temporada {}: {} juveniles · {} promovidos · promedio {}",
            self.season,
            self.prospects.len(),
            self.promoted_count(),
            self.average_overall()
        )
    }
}

/// Resultado completo de cerrar una temporada: quién se retiró, quién
/// cambió de nivel y qué juveniles trajo cada cantera.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeasonLifecycleReport {
    pub season: i32,
    pub retired: Vec<RetirementRecord>,
    pub developed: Vec<DevelopmentRecord>,
    pub intakes: Vec<YouthIntake>,
    pub promoted: Vec<PlayerId>,
}

crate::impl_json_struct!(SeasonLifecycleReport {
    season,
    retired,
    developed,
    intakes,
    promoted,
});

impl SeasonLifecycleReport {
    pub fn intake_for(&self, team: TeamId) -> Option<&YouthIntake> {
        self.intakes.iter().find(|intake| intake.team == team)
    }

    pub fn retirements_for(&self, team: TeamId) -> Vec<&RetirementRecord> {
        self.retired
            .iter()
            .filter(|record| record.team == Some(team))
            .collect()
    }

    pub fn promoted_count(&self) -> usize {
        self.promoted.len()
    }

    /// Noticias cortas para el club del usuario.
    pub fn news_for(&self, team: TeamId) -> Vec<String> {
        let mut lines = Vec::new();
        let retired = self.retirements_for(team);
        if !retired.is_empty() {
            lines.push(format!(
                "Se retiraron: {}",
                retired
                    .iter()
                    .map(|record| format!("{} ({})", record.name, record.age))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if let Some(intake) = self.intake_for(team) {
            if !intake.prospects.is_empty() {
                lines.push(intake.summary());
                for prospect in intake.prospects.iter().filter(|p| p.promoted).take(3) {
                    lines.push(format!("· cantera: {}", prospect.label()));
                }
            }
        }
        let mut grown: Vec<&DevelopmentRecord> = self
            .developed
            .iter()
            .filter(|record| record.team == Some(team) && record.delta() > 0)
            .collect();
        grown.sort_by_key(|record| (-record.delta(), record.player.0));
        for record in grown.into_iter().take(2) {
            lines.push(format!(
                "Progresó: {} {} → {}",
                record.name, record.before, record.after
            ));
        }
        lines
    }
}

// ---------------------------------------------------------------------------
// Ciclo de vida completo
// ---------------------------------------------------------------------------

/// Estado persistente del ciclo de vida: configuración, techos de potencial y
/// archivo de retiros. La carrera lo guarda junto a la partida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerLifecycle {
    config: LifecycleConfig,
    potentials: PotentialBook,
    retired: Vec<RetirementRecord>,
}

impl PlayerLifecycle {
    pub fn new(config: LifecycleConfig) -> Self {
        Self {
            config,
            potentials: PotentialBook::new(),
            retired: Vec::new(),
        }
    }

    pub fn config(&self) -> LifecycleConfig {
        self.config
    }

    pub fn set_config(&mut self, config: LifecycleConfig) {
        self.config = config;
    }

    pub fn potentials(&self) -> &PotentialBook {
        &self.potentials
    }

    pub fn potential(&self, player: PlayerId) -> Option<u8> {
        self.potentials.get(player)
    }

    pub fn retired(&self) -> &[RetirementRecord] {
        &self.retired
    }

    /// Últimos retiros registrados (los más nuevos al final).
    pub fn recent_retirements(&self, count: usize) -> &[RetirementRecord] {
        let start = self.retired.len().saturating_sub(count);
        &self.retired[start..]
    }

    /// Deriva los potenciales que falten (jugadores nuevos o partidas viejas).
    pub fn ensure_potentials(&mut self, world: &World, seed: u64) -> usize {
        self.potentials.ensure(world, seed)
    }

    /// Cierra una temporada: edad y desarrollo, retiros, cantera y promociones.
    ///
    /// `appearances` son los partidos jugados por jugador (los que conoce la
    /// carrera del usuario); para el resto se estiman los minutos por jerarquía
    /// dentro del plantel. Devuelve el reporte completo de la temporada.
    pub fn advance_season(
        &mut self,
        world: &mut World,
        season: i32,
        appearances: &BTreeMap<PlayerId, u32>,
        rounds: usize,
        seed: u64,
    ) -> SeasonLifecycleReport {
        self.ensure_potentials(world, seed);
        let mut report = SeasonLifecycleReport {
            season,
            ..Default::default()
        };

        let team_ids: Vec<TeamId> = world.teams.keys().copied().collect();
        // Promedio de nivel por club para estimar minutos de los clubes IA.
        let averages: BTreeMap<TeamId, u8> = team_ids
            .iter()
            .map(|id| {
                let team = world.team(*id);
                let (total, count) = match team {
                    Some(team) => {
                        let total: u32 = team
                            .squad
                            .iter()
                            .filter_map(|player| world.player(*player))
                            .map(|player| player.overall() as u32)
                            .sum();
                        (total, team.squad.len().max(1) as u32)
                    }
                    None => (0, 1),
                };
                (*id, (total / count) as u8)
            })
            .collect();

        // 1) Edad, retiro y desarrollo de todos los jugadores del mundo.
        let player_ids: Vec<PlayerId> = world.players.keys().copied().collect();
        let mut retired_by_team: BTreeMap<Option<TeamId>, usize> = BTreeMap::new();
        for id in player_ids {
            let Some(snapshot) = world.player(id) else {
                continue;
            };
            let team = snapshot.team;
            let age = snapshot.age.saturating_add(1);
            let overall = snapshot.overall();
            let name = snapshot.name.clone();
            let potential = self.potentials.get(id).unwrap_or(overall);
            let reputation = team
                .and_then(|team| world.team(team))
                .map(|team| team.reputation)
                .unwrap_or(40);
            let average = team
                .and_then(|team| averages.get(&team).copied())
                .unwrap_or(50);
            let minutes = minutes_share(appearances, rounds, snapshot, average);
            let mut rng = Rng::from_parts(
                seed,
                id.0 as u64 ^ (season as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15),
            );
            if let Some(player) = world.player_mut(id) {
                player.age = age;
            }
            if should_retire(&mut rng, age, overall, potential, &self.config.curve) {
                report.retired.push(RetirementRecord {
                    season,
                    player: id,
                    name,
                    age,
                    team,
                    overall,
                });
                *retired_by_team.entry(team).or_insert(0) += 1;
                continue;
            }
            let delta = development_delta(
                age,
                overall,
                potential,
                minutes,
                reputation,
                &self.config.curve,
            );
            if delta == 0 {
                continue;
            }
            let Some(player) = world.player_mut(id) else {
                continue;
            };
            let before = player.overall();
            let position = player.position;
            apply_development(&mut player.attributes, delta, &mut rng);
            enforce_ceiling(&mut player.attributes, position, potential);
            let after = player.overall();
            if after != before {
                report.developed.push(DevelopmentRecord {
                    player: id,
                    name: player.name.clone(),
                    team,
                    age,
                    before,
                    after,
                    potential,
                });
            }
        }

        // 2) Los retirados salen del plantel y del mundo.
        for record in &report.retired {
            world.remove_player(record.player);
        }

        // 3) Cantera: cada club genera juveniles y promueve los que hacen falta.
        for team_id in &team_ids {
            let retired = retired_by_team.get(&Some(*team_id)).copied().unwrap_or(0);
            let mut intake = generate_youth_intake(world, *team_id, season, seed, &self.config);
            let squad_size = world.team(*team_id).map(|team| team.squad.len()).unwrap_or(0);
            let room = (self.config.max_squad as usize).saturating_sub(squad_size);
            let needed = (self.config.min_squad as usize).saturating_sub(squad_size);
            let slots = (retired + needed).min(room);
            let mut promoted = 0;
            for index in 0..intake.prospects.len() {
                if promoted >= slots {
                    break;
                }
                if let Some(id) = promote_prospect(world, &mut intake, index, &mut self.potentials) {
                    report.promoted.push(id);
                    promoted += 1;
                }
            }
            report.intakes.push(intake);
        }

        // 4) Archivo histórico acotado y limpieza de potenciales.
        self.retired.extend(report.retired.iter().cloned());
        let limit = self.config.archive_limit as usize;
        if self.retired.len() > limit {
            let excess = self.retired.len() - limit;
            self.retired.drain(0..excess);
        }
        self.potentials.retain_world(world);
        report
    }
}

impl Jsonable for PlayerLifecycle {
    fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("config".into(), self.config.to_json()),
            ("potentials".into(), self.potentials.to_json()),
            ("retired".into(), self.retired.to_json()),
        ])
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        Ok(Self {
            config: match j.get("config") {
                Some(value) => LifecycleConfig::from_json(value)?,
                None => LifecycleConfig::default(),
            },
            potentials: match j.get("potentials") {
                Some(value) => PotentialBook::from_json(value)?,
                None => PotentialBook::new(),
            },
            retired: match j.get("retired") {
                Some(value) => Vec::<RetirementRecord>::from_json(value)?,
                None => Vec::new(),
            },
        })
    }
}

// ---------------------------------------------------------------------------
// Cantera
// ---------------------------------------------------------------------------

/// Nombres propios del proyecto para los juveniles (inventados, no de PES).
const YOUTH_FIRST_NAMES: &[&str] = &[
    "Aarón", "Baltasar", "Camilo", "Dante", "Elián", "Fabio", "Gael", "Hugo", "Iker",
    "Jano", "Kai", "Lian", "Máximo", "Nahuel", "Orestes", "Piero", "Quimey", "Renato",
    "Simón", "Teo", "Ulises", "Vasco", "Wenceslao", "Yamil", "Zair", "Aitor", "Benjamín",
    "Ciro", "Demian", "Eneas",
];

const YOUTH_LAST_NAMES: &[&str] = &[
    "Albarracín", "Benegas", "Cordero", "Dellavalle", "Escalante", "Ferraroti",
    "Gorriti", "Hualpa", "Igarzábal", "Juncos", "Krauss", "Leyenda", "Mendive",
    "Nazar", "Ovejero", "Peralta", "Quirós", "Rivarola", "Sombra", "Taborda",
    "Ustariz", "Villalba", "Waldman", "Ybarra", "Zavaleta", "Bogado", "Cánepa",
    "Duarte", "Eyzaguirre", "Funes",
];

/// Países que usa el proyecto para las nacionalidades generadas.
const YOUTH_NATIONS: &[&str] = &[
    "Argentina", "Uruguay", "Chile", "Paraguay", "Bolivia", "Perú", "Colombia",
    "Ecuador", "Venezuela", "Brasil", "México", "España", "Italia", "Francia",
    "Alemania", "Inglaterra", "Portugal", "Japón",
];

const GK_POSITIONS: &[Position] = &[Position::Gk];
const DEF_POSITIONS: &[Position] = &[Position::Cb, Position::Cb, Position::Lb, Position::Rb];
const MID_POSITIONS: &[Position] = &[
    Position::Dmf,
    Position::Cmf,
    Position::Cmf,
    Position::Lmf,
    Position::Rmf,
    Position::Amf,
];
const ATT_POSITIONS: &[Position] = &[
    Position::Lwf,
    Position::Rwf,
    Position::Ss,
    Position::Cf,
    Position::Cf,
];

fn youth_name(rng: &mut Rng) -> String {
    let first = YOUTH_FIRST_NAMES[rng.range_usize(0, YOUTH_FIRST_NAMES.len() - 1)];
    let last = YOUTH_LAST_NAMES[rng.range_usize(0, YOUTH_LAST_NAMES.len() - 1)];
    format!("{first} {last}")
}

fn youth_nationality(club_country: &str, rng: &mut Rng) -> String {
    if !club_country.is_empty() && rng.range_u32(0, 99) < 78 {
        return club_country.to_string();
    }
    YOUTH_NATIONS[rng.range_usize(0, YOUTH_NATIONS.len() - 1)].to_string()
}

fn roll_youth_tier(rng: &mut Rng) -> YouthTier {
    match rng.range_u32(0, 99) {
        0..=69 => YouthTier::Normal,
        70..=92 => YouthTier::Good,
        _ => YouthTier::Exceptional,
    }
}

fn weighted_pick(rng: &mut Rng, weights: &[u32]) -> usize {
    let total: u32 = weights.iter().sum();
    if total == 0 {
        return rng.range_usize(0, weights.len().saturating_sub(1));
    }
    let mut roll = rng.range_u32(0, total - 1);
    for (index, weight) in weights.iter().enumerate() {
        if roll < *weight {
            return index;
        }
        roll -= *weight;
    }
    weights.len() - 1
}

/// Posición del juvenil pensando en lo que le falta al plantel.
fn youth_position(squad: &[&Player], rng: &mut Rng) -> Position {
    let goalkeepers = squad.iter().filter(|p| p.position.is_goalkeeper()).count();
    if goalkeepers == 0 {
        return Position::Gk;
    }
    let defenders = squad.iter().filter(|p| p.position.is_defender()).count();
    let midfielders = squad.iter().filter(|p| p.position.is_midfielder()).count();
    let forwards = squad.iter().filter(|p| p.position.is_forward()).count();
    let weights = [
        if goalkeepers < 2 { 2 } else { 0 },
        (6u32.saturating_sub(defenders as u32)).max(1),
        (6u32.saturating_sub(midfielders as u32)).max(1),
        (4u32.saturating_sub(forwards as u32)).max(1),
    ];
    let pool = match weighted_pick(rng, &weights) {
        0 => GK_POSITIONS,
        1 => DEF_POSITIONS,
        2 => MID_POSITIONS,
        _ => ATT_POSITIONS,
    };
    pool[rng.range_usize(0, pool.len() - 1)]
}

fn next_free_number(world: &World, team: &Team) -> u8 {
    let used: BTreeSet<u8> = team
        .squad
        .iter()
        .filter_map(|player| world.player(*player))
        .map(|player| player.number)
        .collect();
    (1..=99).find(|number| !used.contains(number)).unwrap_or(99)
}

/// Genera la camada de juveniles de un club para una temporada.
///
/// Es determinista: la semilla combina la de la carrera, la temporada y el id
/// del club. La calidad sigue una distribución sesgada: la mayoría normales,
/// algunos buenos y pocos excepcionales.
pub fn generate_youth_intake(
    world: &World,
    team: TeamId,
    season: i32,
    seed: u64,
    config: &LifecycleConfig,
) -> YouthIntake {
    let mut intake = YouthIntake {
        team,
        season,
        prospects: Vec::new(),
    };
    let Some(club) = world.team(team) else {
        return intake;
    };
    // Las selecciones no tienen cantera: se detectan por nombre de país, igual
    // que en [`crate::international::national_teams`].
    if crate::international::country_of_name(&club.name).is_some() {
        return intake;
    }
    let mut rng = Rng::from_parts(
        seed ^ (season as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15),
        team.0 as u64 ^ 0xCA17_EA00,
    );
    let squad: Vec<&Player> = club
        .squad
        .iter()
        .filter_map(|player| world.player(*player))
        .collect();
    let needed = (config.min_squad as usize)
        .saturating_sub(squad.len())
        .min(config.max_youth as usize);
    let count = (config.youth_per_club as usize).max(needed);
    let mut used_numbers: BTreeSet<u8> = squad.iter().map(|player| player.number).collect();
    let reputation_bonus = (club.reputation as i32 - 50) / 8;

    for _ in 0..count {
        let position = youth_position(&squad, &mut rng);
        let age = 16 + rng.range_u32(0, 2) as u8;
        let nationality = youth_nationality(&club.country, &mut rng);
        let name = youth_name(&mut rng);
        let number = (1..=99)
            .find(|number| !used_numbers.contains(number))
            .unwrap_or(99);
        used_numbers.insert(number);
        let tier = roll_youth_tier(&mut rng);
        let base = tier.base_overall() as i32 + reputation_bonus + rng.range_u32(0, 6) as i32 - 3;
        let target = base.clamp(35, 90) as u8;

        let mut player = crate::import::generate_player(team, position, number, &name);
        player.age = age;
        player.nationality = nationality;
        player.shirt_name = name
            .split_whitespace()
            .last()
            .unwrap_or(&name)
            .to_uppercase();
        let adjustment = target as i32 - player.overall() as i32;
        player.attributes.adjust(adjustment);
        let overall = player.overall();
        let potential = (overall as u32 + tier.potential_bonus(&mut rng)).min(99) as u8;
        intake.prospects.push(YouthProspect {
            player,
            potential: potential.max(overall),
            tier,
            promoted: false,
        });
    }
    intake
}

/// Promueve un juvenil al primer equipo y registra su potencial.
fn promote_prospect(
    world: &mut World,
    intake: &mut YouthIntake,
    index: usize,
    potentials: &mut PotentialBook,
) -> Option<PlayerId> {
    let number = {
        let club = world.team(intake.team)?;
        next_free_number(world, club)
    };
    let prospect = intake.prospects.get_mut(index)?;
    if prospect.promoted {
        return None;
    }
    let mut player = prospect.player.clone();
    player.id = PlayerId(0);
    player.number = number;
    player.team = Some(intake.team);
    let id = world.add_player(player);
    prospect.player.id = id;
    prospect.promoted = true;
    potentials.set(id, prospect.potential);
    Some(id)
}

// ---------------------------------------------------------------------------
// Helpers internos
// ---------------------------------------------------------------------------

fn minutes_share(
    appearances: &BTreeMap<PlayerId, u32>,
    rounds: usize,
    player: &Player,
    team_average: u8,
) -> f32 {
    if rounds == 0 {
        return 0.5;
    }
    match appearances.get(&player.id) {
        Some(played) => (*played as f32 / rounds as f32).clamp(0.0, 1.0),
        None => {
            // Clubes IA (o jugadores sin registro): los mejores del plantel
            // juegan más. Nunca es cero para no congelar a nadie.
            let edge = player.overall() as i32 - team_average as i32;
            (0.5 + edge as f32 / 40.0).clamp(0.1, 1.0)
        }
    }
}

fn apply_development(attributes: &mut Attributes, delta: i32, rng: &mut Rng) {
    if delta == 0 {
        return;
    }
    let mut bump = |value: &mut u8| {
        let jitter = rng.range_u32(0, 2) as i32 - 1;
        *value = (*value as i32 + delta + jitter).clamp(1, 99) as u8;
    };
    bump(&mut attributes.pace);
    bump(&mut attributes.acceleration);
    bump(&mut attributes.shooting);
    bump(&mut attributes.finishing);
    bump(&mut attributes.passing);
    bump(&mut attributes.vision);
    bump(&mut attributes.dribbling);
    bump(&mut attributes.ball_control);
    bump(&mut attributes.defending);
    bump(&mut attributes.tackling);
    bump(&mut attributes.physical);
    bump(&mut attributes.stamina);
    bump(&mut attributes.gk_reflexes);
    bump(&mut attributes.gk_handling);
}

/// Baja atributos hasta que el nivel del jugador no supere su potencial.
fn enforce_ceiling(attributes: &mut Attributes, position: Position, potential: u8) {
    let mut guard = 0;
    while attributes.weighted_overall(position) > potential && guard < 12 {
        attributes.adjust(-1);
        guard += 1;
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Foot;

    fn player(age: u8, overall: u8) -> Player {
        let mut attributes = Attributes::default();
        attributes.adjust(overall as i32 - attributes.weighted_overall(Position::Cmf) as i32);
        Player {
            id: PlayerId(1),
            name: "Jugador de Prueba".into(),
            shirt_name: "PRUEBA".into(),
            number: 10,
            position: Position::Cmf,
            secondary_positions: Vec::new(),
            age,
            nationality: "Argentina".into(),
            foot: Foot::Right,
            height_cm: 180,
            weight_kg: 75,
            attributes,
            team: None,
            condition: 100,
            form: 0,
        }
    }

    #[test]
    fn curve_grows_to_the_peak_then_declines() {
        let curve = DevelopmentCurve::standard();
        let potential = 95u8;
        let mut overall = 50u8;
        let mut history = Vec::new();
        for age in 16..=MAX_AGE {
            history.push((age, overall));
            let delta = development_delta(age, overall, potential, 0.8, 70, &curve);
            overall = (overall as i32 + delta).clamp(1, potential as i32) as u8;
        }
        let mut best = history[0];
        for entry in &history {
            if entry.1 > best.1 {
                best = *entry;
            }
        }
        assert!(
            best.0 >= curve.peak_start && best.0 <= curve.peak_end + 2,
            "el pico debe caer en la meseta etaria, fue a los {}",
            best.0
        );
        assert!(best.1 > 50, "tiene que crecer desde el nivel inicial");
        let last = *history.last().unwrap();
        assert!(
            last.1 < best.1,
            "después del pico tiene que bajar ({:?} vs {})",
            last,
            best.1
        );
        // La curva no es monótona: sube y baja de verdad.
        assert!(history.windows(2).any(|pair| pair[1].1 > pair[0].1));
        assert!(history.windows(2).any(|pair| pair[1].1 < pair[0].1));
    }

    #[test]
    fn potential_is_the_ceiling() {
        let curve = DevelopmentCurve::standard();
        // Un jugador que ya llegó a su techo no crece más.
        for age in 16..=28 {
            assert_eq!(
                development_delta(age, 80, 80, 1.0, 99, &curve),
                0,
                "no debe crecer pasando el potencial (edad {age})"
            );
        }
        // Aunque tenga margen, el nivel aplicado nunca supera el techo.
        let mut overall = 78u8;
        let potential = 81u8;
        for age in 16..=30 {
            let delta = development_delta(age, overall, potential, 1.0, 90, &curve);
            let next = (overall as i32 + delta).clamp(1, potential as i32) as u8;
            assert!(next <= potential);
            overall = next;
        }
        assert_eq!(overall, potential);
    }

    #[test]
    fn minutes_and_club_quality_matter() {
        let curve = DevelopmentCurve::standard();
        let bench = development_delta(18, 60, 90, 0.0, 50, &curve);
        let starter = development_delta(18, 60, 90, 1.0, 50, &curve);
        assert!(starter >= bench, "{starter} vs {bench}");
        let small_club = development_delta(18, 60, 90, 1.0, 20, &curve);
        let big_club = development_delta(18, 60, 90, 1.0, 90, &curve);
        assert!(big_club >= small_club, "{big_club} vs {small_club}");
    }

    #[test]
    fn retirement_probability_grows_with_age_and_is_forced_at_the_limit() {
        let curve = DevelopmentCurve::standard();
        let young = retirement_probability(25, 70, 80, &curve);
        assert_eq!(young, 0.0);
        let mut previous = 0.0f32;
        for age in 30..MAX_AGE {
            let chance = retirement_probability(age, 70, 80, &curve);
            assert!(
                chance > previous,
                "la probabilidad debe subir con la edad: {age} -> {chance}"
            );
            previous = chance;
        }
        assert_eq!(retirement_probability(MAX_AGE, 70, 80, &curve), 1.0);
        // En la edad límite se retira siempre, sin importar la tirada.
        for seed in 0..20 {
            let mut rng = Rng::new(seed);
            assert!(should_retire(&mut rng, MAX_AGE, 90, 90, &curve));
        }
        // Un jugador flojo para su edad tiene más chance que uno bueno.
        let weak = retirement_probability(34, 45, 60, &curve);
        let strong = retirement_probability(34, 85, 90, &curve);
        assert!(weak > strong, "{weak} vs {strong}");
    }

    #[test]
    fn potential_derivation_is_deterministic_and_bounded() {
        let mut sample = player(20, 62);
        sample.id = PlayerId(42);
        let first = derive_potential(&sample, 7);
        let second = derive_potential(&sample, 7);
        assert_eq!(first, second);
        assert!(first >= sample.overall());
        assert!(first <= 99);
        let mut book = PotentialBook::new();
        let mut world = World::empty();
        world.add_player(sample.clone());
        assert_eq!(book.ensure(&world, 7), 1);
        assert_eq!(book.ensure(&world, 7), 0);
        assert_eq!(book.get(PlayerId(42)), Some(first));
        book.set(PlayerId(42), 200);
        assert_eq!(book.get(PlayerId(42)), Some(99));
    }

    #[test]
    fn youth_generation_is_deterministic_and_skews_normal() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let config = LifecycleConfig::standard();
        let first = generate_youth_intake(&world, team, 2030, 99, &config);
        let second = generate_youth_intake(&world, team, 2030, 99, &config);
        assert_eq!(first, second);
        assert_eq!(first.prospects.len(), config.youth_per_club as usize);
        let other = generate_youth_intake(&world, team, 2031, 99, &config);
        assert_ne!(first, other, "otra temporada trae otra camada");

        let mut normal = 0usize;
        let mut good = 0usize;
        let mut exceptional = 0usize;
        for team in world.teams.keys().take(40) {
            for season in 2026..2036 {
                let intake = generate_youth_intake(&world, *team, season, 1234, &config);
                for prospect in &intake.prospects {
                    match prospect.tier {
                        YouthTier::Normal => normal += 1,
                        YouthTier::Good => good += 1,
                        YouthTier::Exceptional => exceptional += 1,
                    }
                    assert!(!prospect.player.name.is_empty());
                    assert!(prospect.potential >= prospect.overall());
                }
            }
        }
        let total = normal + good + exceptional;
        assert!(total > 0);
        assert!(normal > good, "la mayoría debe ser normal: {normal}/{total}");
        assert!(good > exceptional, "los excepcionales son los menos: {exceptional}");
        assert!(exceptional * 5 < total, "excepcionales: {exceptional}/{total}");
    }

    #[test]
    fn national_teams_do_not_get_youth_intakes() {
        let world = World::sample();
        let national = crate::international::national_teams(&world);
        assert!(!national.is_empty(), "el mundo de ejemplo tiene selecciones");
        let config = LifecycleConfig::standard();
        for entry in national.iter().take(4) {
            let intake = generate_youth_intake(&world, entry.team, 2030, 7, &config);
            assert!(
                intake.prospects.is_empty(),
                "una selección no tiene cantera: {}",
                entry.team.0
            );
        }
    }

    #[test]
    fn season_advance_rearms_squads_and_respects_the_squad_limit() {
        let mut world = World::empty();
        for index in 0..4 {
            let team = world.create_team(format!("Club {index}"));
            if let Some(club) = world.team_mut(team) {
                club.reputation = 60;
            }
            for number in 1..=11u8 {
                let position = if number == 1 {
                    Position::Gk
                } else if number <= 5 {
                    Position::Cb
                } else if number <= 8 {
                    Position::Cmf
                } else {
                    Position::Cf
                };
                let mut generated = crate::import::generate_player(
                    team,
                    position,
                    number,
                    &format!("Veterano {index} {number}"),
                );
                // Todos al borde del retiro obligatorio.
                generated.age = MAX_AGE - 1;
                world.add_player(generated);
            }
        }
        let config = LifecycleConfig {
            youth_per_club: 3,
            max_youth: 6,
            min_squad: 12,
            max_squad: 14,
            ..LifecycleConfig::standard()
        };
        let mut lifecycle = PlayerLifecycle::new(config);
        let mut total_promoted = 0;
        let mut total_retired = 0;
        for season in 2026..2031 {
            let report = lifecycle.advance_season(&mut world, season, &BTreeMap::new(), 0, 55);
            total_promoted += report.promoted_count();
            total_retired += report.retired.len();
            for team in world.teams.values() {
                assert!(
                    team.squad.len() <= config.max_squad as usize,
                    "plantel de {} excede el límite",
                    team.squad.len()
                );
                assert!(!team.squad.is_empty());
                for player in &team.squad {
                    assert!(world.player(*player).is_some());
                }
            }
            assert!(world.validate().is_empty(), "{:?}", world.validate());
        }
        // Los veteranos se retiraron y la cantera los reemplazó.
        assert!(total_retired > 0);
        assert!(total_promoted > 0);
        assert!(world
            .players
            .values()
            .any(|player| player.age <= 23));
        assert!(lifecycle.potentials().len() <= world.players.len());
    }

    #[test]
    fn lifecycle_json_roundtrip() {
        let mut world = World::sample();
        let mut lifecycle = PlayerLifecycle::new(LifecycleConfig::standard());
        lifecycle.advance_season(&mut world, 2027, &BTreeMap::new(), 10, 3);
        let json = lifecycle.to_json();
        let text = json.to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        let back = PlayerLifecycle::from_json(&parsed).unwrap();
        assert_eq!(back, lifecycle);
        // Una partida vieja sin el campo se migra a la configuración estándar.
        let empty = PlayerLifecycle::from_json(&rb_core::json::parse("{}").unwrap()).unwrap();
        assert_eq!(empty.config(), LifecycleConfig::standard());
    }

    #[test]
    fn career_phase_covers_the_whole_curve() {
        let curve = DevelopmentCurve::standard();
        assert_eq!(curve.phase(17), CareerPhase::Growth);
        assert_eq!(curve.phase(24), CareerPhase::Prime);
        assert_eq!(curve.phase(28), CareerPhase::Prime);
        assert_eq!(curve.phase(29), CareerPhase::Plateau);
        assert_eq!(curve.phase(31), CareerPhase::Decline);
        assert_eq!(curve.phase(MAX_AGE), CareerPhase::Retirement);
    }
}
