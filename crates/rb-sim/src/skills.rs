//! Habilidades de jugador (Player Skills): catálogo, perfil y efectos.
//!
//! `rb-data` documenta el catálogo de habilidades de jugador de PES, pero el
//! modelo actual de [`rb_data::Player`] no expone todavía el conjunto de
//! habilidades. Este módulo es el puente del motor: define el catálogo que
//! consume la simulación ([`PlayerSkill`], [`PlayerSkills`]), el perfil
//! opcional que lo acompaña ([`PlayerProfile`], [`PesAttributes`]) y las
//! funciones puras que traducen cada habilidad a un efecto numérico.
//!
//! Sin perfil ([`PlayerProfile::default`]) todos los efectos son neutros: el
//! partido se comporta exactamente como antes de que existieran las
//! habilidades. Cuando `rb-data` agregue el catálogo a su modelo, alcanza con
//! completar [`PlayerProfile::from_data_player`] para que llegue al motor.

use rb_data::Player as DataPlayer;

/// Habilidad de jugador con efecto medible en la simulación.
///
/// El catálogo sigue las habilidades de PES que el motor puede hacer notar en
/// el juego: pase, remate, técnica, defensa, físico, liderazgo, penal y
/// arquero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlayerSkill {
    /// Pase incisivo: menos error al pasar entre líneas (pase filtrado).
    IncisivePass,
    /// Tiro colocado: menos dispersión y mejor dirección en el remate.
    FinesseShot,
    /// Trivela: comba con el exterior del pie (más efecto en remates y centros).
    Trivela,
    /// Anticipación: lee antes el pase y reacciona más rápido sin balón.
    Anticipation,
    /// Primer toque: recibe mejor cualquier balón (menos error de recepción).
    FirstTouch,
    /// Marcaje: se pega más al rival y ajusta antes el desmarque.
    ManMarking,
    /// Cabezazo: gana más duelos aéreos y cabecea con más calidad.
    Heading,
    /// Velocidad: más punta y más arranque (sprint).
    SprintSpeed,
    /// Físico: aguanta mejor el balón bajo presión y en el contacto.
    Strength,
    /// Líder: mejora leve a los compañeros cercanos.
    Leader,
    /// Especialista en penales: menos dispersión y más acierto desde los once.
    PenaltySpecialist,
    /// Arquero con reflejos: estirada más larga y más atajadas.
    GkReflexes,
}

impl PlayerSkill {
    /// Todo el catálogo, en orden estable (el índice es la posición en el
    /// bitmask y en las métricas).
    pub const ALL: [PlayerSkill; 12] = [
        PlayerSkill::IncisivePass,
        PlayerSkill::FinesseShot,
        PlayerSkill::Trivela,
        PlayerSkill::Anticipation,
        PlayerSkill::FirstTouch,
        PlayerSkill::ManMarking,
        PlayerSkill::Heading,
        PlayerSkill::SprintSpeed,
        PlayerSkill::Strength,
        PlayerSkill::Leader,
        PlayerSkill::PenaltySpecialist,
        PlayerSkill::GkReflexes,
    ];

    /// Cantidad de habilidades del catálogo.
    pub const COUNT: usize = PlayerSkill::ALL.len();

    /// Índice estable dentro del catálogo (0..[`PlayerSkill::COUNT`]).
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Nombre visible en español.
    pub const fn name(self) -> &'static str {
        match self {
            PlayerSkill::IncisivePass => "Pase incisivo",
            PlayerSkill::FinesseShot => "Tiro colocado",
            PlayerSkill::Trivela => "Trivela",
            PlayerSkill::Anticipation => "Anticipación",
            PlayerSkill::FirstTouch => "Primer toque",
            PlayerSkill::ManMarking => "Marcaje",
            PlayerSkill::Heading => "Cabezazo",
            PlayerSkill::SprintSpeed => "Velocidad",
            PlayerSkill::Strength => "Físico",
            PlayerSkill::Leader => "Líder",
            PlayerSkill::PenaltySpecialist => "Especialista en penales",
            PlayerSkill::GkReflexes => "Reflejos de arquero",
        }
    }

    /// Identificador ASCII estable (guardados, UI, telemétricas).
    pub const fn code(self) -> &'static str {
        match self {
            PlayerSkill::IncisivePass => "incisive_pass",
            PlayerSkill::FinesseShot => "finesse_shot",
            PlayerSkill::Trivela => "trivela",
            PlayerSkill::Anticipation => "anticipation",
            PlayerSkill::FirstTouch => "first_touch",
            PlayerSkill::ManMarking => "man_marking",
            PlayerSkill::Heading => "heading",
            PlayerSkill::SprintSpeed => "sprint_speed",
            PlayerSkill::Strength => "strength",
            PlayerSkill::Leader => "leader",
            PlayerSkill::PenaltySpecialist => "penalty_specialist",
            PlayerSkill::GkReflexes => "gk_reflexes",
        }
    }

    /// Efecto concreto en el motor, en una línea.
    pub const fn description(self) -> &'static str {
        match self {
            PlayerSkill::IncisivePass => "menos error de puntería en el pase filtrado",
            PlayerSkill::FinesseShot => "menos dispersión en el remate colocado",
            PlayerSkill::Trivela => "más comba en remates y centros",
            PlayerSkill::Anticipation => "intercepta antes y ajusta antes la marca",
            PlayerSkill::FirstTouch => "menos error al recibir",
            PlayerSkill::ManMarking => "marca más pegado y con menos distancia",
            PlayerSkill::Heading => "mejor duelo aéreo y mejor cabezazo",
            PlayerSkill::SprintSpeed => "más velocidad punta y arranque",
            PlayerSkill::Strength => "aguanta mejor el balón en el contacto",
            PlayerSkill::Leader => "mejora leve a compañeros cercanos",
            PlayerSkill::PenaltySpecialist => "menos dispersión y más acierto en penales",
            PlayerSkill::GkReflexes => "estirada más larga y más atajadas",
        }
    }

    /// Habilidad a partir de su identificador ASCII.
    pub fn from_code(code: &str) -> Option<Self> {
        PlayerSkill::ALL
            .into_iter()
            .find(|skill| skill.code().eq_ignore_ascii_case(code))
    }
}

/// Conjunto de habilidades de un jugador, como bitmask.
///
/// Es `Copy`, barato de comparar y de guardar. El vacío
/// ([`PlayerSkills::empty`]) es el estado por defecto y significa "sin
/// habilidades": todos los efectos del motor vuelven a ser neutros.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct PlayerSkills {
    bits: u16,
}

impl PlayerSkills {
    /// Conjunto vacío: sin habilidades, sin efectos.
    pub const NONE: Self = Self { bits: 0 };

    /// Conjunto vacío (sin habilidades).
    pub const fn empty() -> Self {
        Self::NONE
    }

    /// Conjunto desde el bitmask crudo.
    pub const fn from_bits(bits: u16) -> Self {
        Self { bits }
    }

    /// Bitmask crudo.
    pub const fn bits(self) -> u16 {
        self.bits
    }

    /// No tiene ninguna habilidad.
    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// Cantidad de habilidades.
    pub const fn len(self) -> u32 {
        self.bits.count_ones()
    }

    /// Tiene la habilidad.
    pub const fn has(self, skill: PlayerSkill) -> bool {
        self.bits & (1 << skill.index()) != 0
    }

    /// Agrega la habilidad.
    pub fn insert(&mut self, skill: PlayerSkill) {
        self.bits |= 1 << skill.index();
    }

    /// Quita la habilidad.
    pub fn remove(&mut self, skill: PlayerSkill) {
        self.bits &= !(1 << skill.index());
    }

    /// Copia con la habilidad agregada (para encadenar).
    pub fn with(mut self, skill: PlayerSkill) -> Self {
        self.insert(skill);
        self
    }

    /// Unión de dos conjuntos.
    pub const fn union(self, other: Self) -> Self {
        Self {
            bits: self.bits | other.bits,
        }
    }

    /// Intersección de dos conjuntos.
    pub const fn intersection(self, other: Self) -> Self {
        Self {
            bits: self.bits & other.bits,
        }
    }

    /// Contiene todas las habilidades de `other`.
    pub const fn contains_all(self, other: Self) -> bool {
        self.bits & other.bits == other.bits
    }

    /// Recorre las habilidades presentes en orden de catálogo.
    pub fn iter(self) -> impl Iterator<Item = PlayerSkill> {
        PlayerSkill::ALL
            .into_iter()
            .filter(move |skill| self.has(*skill))
    }

    /// Conjunto desde identificadores ASCII (ignora los desconocidos).
    pub fn from_codes<'a>(codes: impl IntoIterator<Item = &'a str>) -> Self {
        let mut skills = Self::NONE;
        for code in codes {
            if let Some(skill) = PlayerSkill::from_code(code) {
                skills.insert(skill);
            }
        }
        skills
    }

    /// Identificadores ASCII de las habilidades presentes.
    pub fn codes(self) -> Vec<&'static str> {
        self.iter().map(|skill| skill.code()).collect()
    }

    // -----------------------------------------------------------------
    // Efectos numéricos que consume el motor
    // -----------------------------------------------------------------

    /// Escala del error de puntería de un pase (1.0 = sin cambio).
    ///
    /// `IncisivePass` sólo ayuda al pase filtrado, que es su especialidad.
    pub fn pass_error_scale(self, through: bool) -> f32 {
        if through && self.has(PlayerSkill::IncisivePass) {
            0.60
        } else {
            1.0
        }
    }

    /// Escala de la dispersión lateral de un remate (1.0 = sin cambio).
    pub fn shot_spread_scale(self) -> f32 {
        if self.has(PlayerSkill::FinesseShot) {
            0.72
        } else {
            1.0
        }
    }

    /// Efecto adicional (rad/s) que la trivela le da al balón.
    ///
    /// Se suma al efecto natural del remate colocado: el exterior del pie
    /// busca el arco desde el lado del aim.
    pub fn trivela_spin(self, aim_offset: f32, power: f32) -> f32 {
        if self.has(PlayerSkill::Trivela) {
            let side = if aim_offset >= 0.0 { 1.0 } else { -1.0 };
            side * (2.5 + power.clamp(0.0, 1.0) * 3.0)
        } else {
            0.0
        }
    }

    /// Bonus (0..1) de anticipación sin balón.
    pub fn anticipation_bonus(self) -> f32 {
        if self.has(PlayerSkill::Anticipation) {
            0.10
        } else {
            0.0
        }
    }

    /// Bonus (0..1) de reacción y ajuste de marca.
    pub fn mark_reaction_bonus(self) -> f32 {
        if self.has(PlayerSkill::Anticipation) {
            0.08
        } else {
            0.0
        }
    }

    /// Alcance extra (m) para interceptar pases y balones sueltos.
    pub fn intercept_reach_bonus(self) -> f32 {
        if self.has(PlayerSkill::Anticipation) {
            0.08
        } else {
            0.0
        }
    }

    /// Habilidad de primer toque normalizada (0 = sin cambio, 1 = presente).
    ///
    /// El motor la convierte en metros de error menos al recibir (ver
    /// [`crate::spatial::FirstTouchInput::touch_skill`]).
    pub fn first_touch_skill(self) -> f32 {
        if self.has(PlayerSkill::FirstTouch) {
            1.0
        } else {
            0.0
        }
    }

    /// Escala de la distancia de marcaje (1.0 = sin cambio; < 1 = más pegado).
    pub fn mark_gap_scale(self) -> f32 {
        if self.has(PlayerSkill::ManMarking) {
            0.82
        } else {
            1.0
        }
    }

    /// Bonus a la habilidad aérea (escala 0..100 de [`crate::tactics::aerial_skill`]).
    pub fn aerial_skill_bonus(self) -> f32 {
        if self.has(PlayerSkill::Heading) {
            8.0
        } else {
            0.0
        }
    }

    /// Escala de la velocidad punta (1.0 = sin cambio).
    pub fn speed_scale(self) -> f32 {
        if self.has(PlayerSkill::SprintSpeed) {
            1.05
        } else {
            1.0
        }
    }

    /// Escala de la aceleración (1.0 = sin cambio).
    pub fn acceleration_scale(self) -> f32 {
        if self.has(PlayerSkill::SprintSpeed) {
            1.06
        } else {
            1.0
        }
    }

    /// Bonus al balance al proteger el balón (escala 0..1).
    pub fn shield_balance_bonus(self) -> f32 {
        if self.has(PlayerSkill::Strength) {
            0.08
        } else {
            0.0
        }
    }

    /// Bonus al radio corporal al proteger el balón (m).
    pub fn shield_radius_bonus(self) -> f32 {
        if self.has(PlayerSkill::Strength) {
            0.04
        } else {
            0.0
        }
    }

    /// Aura de liderazgo (0..1) que recibe un compañero a `distance` metros.
    pub fn leader_aura(self, distance: f32) -> f32 {
        if self.has(PlayerSkill::Leader) && distance <= LEADER_RADIUS_M {
            (1.0 - distance / LEADER_RADIUS_M).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Escala de la dispersión del remate de penal (1.0 = sin cambio).
    pub fn penalty_spread_scale(self) -> f32 {
        if self.has(PlayerSkill::PenaltySpecialist) {
            0.80
        } else {
            1.0
        }
    }

    /// Bonus a la probabilidad de gol de un penal pateado por la IA.
    pub fn penalty_goal_bonus(self) -> f32 {
        if self.has(PlayerSkill::PenaltySpecialist) {
            0.05
        } else {
            0.0
        }
    }

    /// Bonus a la probabilidad de dar en el arco en la tanda.
    pub fn penalty_on_target_bonus(self) -> f32 {
        if self.has(PlayerSkill::PenaltySpecialist) {
            0.03
        } else {
            0.0
        }
    }

    /// Bonus a los reflejos del arquero, en puntos de atributo (0..99).
    pub fn keeper_reflex_bonus(self) -> f32 {
        if self.has(PlayerSkill::GkReflexes) {
            6.0
        } else {
            0.0
        }
    }

    /// Alcance extra (m) de la estirada del arquero.
    pub fn keeper_reach_bonus(self) -> f32 {
        if self.has(PlayerSkill::GkReflexes) {
            0.12
        } else {
            0.0
        }
    }

    /// Bonus a la probabilidad de atajada de un penal (tanda y ejecución).
    pub fn keeper_penalty_bonus(self) -> f32 {
        if self.has(PlayerSkill::GkReflexes) {
            0.04
        } else {
            0.0
        }
    }
}

/// Radio (m) de la influencia de un líder sobre sus compañeros.
pub const LEADER_RADIUS_M: f32 = 15.0;

/// Atributos numéricos estilo PES que acompañan a las habilidades.
///
/// Son valores 1..N con los máximos del juego original (pie malo 1..4, forma
/// 1..8, resistencia a lesiones 1..3). El valor por defecto es el neutro: los
/// factores que expone devuelven 1.0 sin perfil cargado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PesAttributes {
    /// Uso del pie malo (1..4).
    pub weak_foot_usage: u8,
    /// Precisión del pie malo (1..4).
    pub weak_foot_accuracy: u8,
    /// Forma (1..8).
    pub form: u8,
    /// Resistencia a lesiones (1..3).
    pub injury_resistance: u8,
    /// Regularidad (1..8).
    pub consistency: u8,
}

impl Default for PesAttributes {
    fn default() -> Self {
        // Valores neutros: los factores de abajo devuelven exactamente 1.0.
        Self {
            weak_foot_usage: 2,
            weak_foot_accuracy: 2,
            form: 4,
            injury_resistance: 2,
            consistency: 4,
        }
    }
}

impl PesAttributes {
    /// Factor de error por forma (0.96..1.03, neutro = 1.0): más forma, menos
    /// error.
    pub fn form_factor(&self) -> f32 {
        (1.0 - (self.form as f32 - 4.0) * 0.01).clamp(0.96, 1.03)
    }

    /// Factor de riesgo de lesión (0.9..1.1, neutro = 1.0).
    pub fn injury_resistance_factor(&self) -> f32 {
        (1.0 - (self.injury_resistance as f32 - 2.0) * 0.1).clamp(0.9, 1.1)
    }

    /// Factor de error por pie malo (0.96..1.02, neutro = 1.0).
    pub fn weak_foot_factor(&self) -> f32 {
        (1.0 - (self.weak_foot_accuracy as f32 - 2.0) * 0.02).clamp(0.94, 1.02)
    }
}

/// Perfil de un jugador: habilidades más atributos PES opcionales.
///
/// Es lo que el motor guarda en [`crate::player::MatchPlayer`] y lo que el
/// adaptador de datos ([`PlayerProfile::from_data_player`]) devolvería cuando
/// `rb-data` exponga el catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlayerProfile {
    /// Habilidades del jugador.
    pub skills: PlayerSkills,
    /// Atributos numéricos estilo PES.
    pub pes: PesAttributes,
}

impl PlayerProfile {
    /// Perfil sin habilidades ni atributos extra (neutro).
    pub const fn neutral() -> Self {
        Self {
            skills: PlayerSkills::NONE,
            pes: PesAttributes {
                weak_foot_usage: 2,
                weak_foot_accuracy: 2,
                form: 4,
                injury_resistance: 2,
                consistency: 4,
            },
        }
    }

    /// Perfil con un conjunto de habilidades y atributos PES neutros.
    pub const fn new(skills: PlayerSkills) -> Self {
        Self {
            skills,
            pes: PlayerProfile::neutral().pes,
        }
    }

    /// Perfil con un conjunto de habilidades y atributos PES dados.
    pub const fn with_pes(skills: PlayerSkills, pes: PesAttributes) -> Self {
        Self { skills, pes }
    }

    /// Perfil que expone un jugador de `rb-data`, si lo tiene.
    ///
    /// El modelo actual de [`rb_data::Player`] no tiene campo de habilidades ni
    /// de atributos PES: devuelve `None` y el motor juega sin efectos, igual
    /// que antes. Cuando `rb-data` agregue el catálogo, este es el único punto
    /// que hay que completar para que llegue a [`crate::player::MatchPlayer`].
    pub fn from_data_player(_player: &DataPlayer) -> Option<Self> {
        None
    }
}

/// Contadores de activación por habilidad: métricas agregadas del partido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillUsage {
    counts: [u32; PlayerSkill::COUNT],
}

impl Default for SkillUsage {
    fn default() -> Self {
        Self {
            counts: [0; PlayerSkill::COUNT],
        }
    }
}

impl SkillUsage {
    /// Registra una activación de la habilidad.
    pub fn record(&mut self, skill: PlayerSkill) {
        self.counts[skill.index()] += 1;
    }

    /// Activaciones registradas de una habilidad.
    pub fn count(&self, skill: PlayerSkill) -> u32 {
        self.counts[skill.index()]
    }

    /// Total de activaciones.
    pub fn total(&self) -> u32 {
        self.counts.iter().sum()
    }

    /// Contadores crudos por índice de catálogo.
    pub fn counts(&self) -> &[u32; PlayerSkill::COUNT] {
        &self.counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_complete_and_round_trips_codes() {
        assert_eq!(PlayerSkill::ALL.len(), PlayerSkill::COUNT);
        let mut seen = std::collections::BTreeSet::new();
        for (index, skill) in PlayerSkill::ALL.into_iter().enumerate() {
            assert_eq!(skill.index(), index);
            assert!(
                seen.insert(skill.code()),
                "código repetido: {}",
                skill.code()
            );
            assert_eq!(PlayerSkill::from_code(skill.code()), Some(skill));
            assert!(!skill.name().is_empty());
            assert!(!skill.description().is_empty());
        }
        assert_eq!(PlayerSkill::from_code("no_existe"), None);
    }

    #[test]
    fn bitset_inserts_removes_and_iterates_in_catalog_order() {
        let mut skills = PlayerSkills::empty();
        assert!(skills.is_empty());
        assert_eq!(skills.len(), 0);
        skills.insert(PlayerSkill::Trivela);
        skills.insert(PlayerSkill::IncisivePass);
        assert!(skills.has(PlayerSkill::Trivela));
        assert!(!skills.has(PlayerSkill::Leader));
        assert_eq!(
            skills.iter().collect::<Vec<_>>(),
            vec![PlayerSkill::IncisivePass, PlayerSkill::Trivela]
        );
        assert_eq!(skills.len(), 2);
        skills.remove(PlayerSkill::Trivela);
        assert!(!skills.has(PlayerSkill::Trivela));
        assert_eq!(skills.codes(), vec!["incisive_pass"]);
        assert_eq!(
            PlayerSkills::from_codes(["leader", "no_existe"]).bits(),
            1 << 9
        );
        let union = PlayerSkills::from_codes(["lead"]).union(PlayerSkills::from_codes(["trivela"]));
        // "lead" no es un código válido: sólo queda trivela.
        assert_eq!(union.codes(), vec!["trivela"]);
        assert!(PlayerSkills::from_codes(["trivela", "leader"])
            .contains_all(PlayerSkills::from_codes(["leader"])));
    }

    #[test]
    fn default_profile_is_neutral() {
        let profile = PlayerProfile::default();
        assert_eq!(profile, PlayerProfile::neutral());
        assert!(profile.skills.is_empty());
        assert_eq!(profile.pes.form_factor(), 1.0);
        assert_eq!(profile.pes.injury_resistance_factor(), 1.0);
        assert_eq!(profile.pes.weak_foot_factor(), 1.0);
        // Sin perfil no hay efectos: todos los multiplicadores son neutros.
        let skills = profile.skills;
        assert_eq!(skills.pass_error_scale(true), 1.0);
        assert_eq!(skills.shot_spread_scale(), 1.0);
        assert_eq!(skills.trivela_spin(1.0, 1.0), 0.0);
        assert_eq!(skills.first_touch_skill(), 0.0);
        assert_eq!(skills.mark_gap_scale(), 1.0);
        assert_eq!(skills.aerial_skill_bonus(), 0.0);
        assert_eq!(skills.speed_scale(), 1.0);
        assert_eq!(skills.penalty_spread_scale(), 1.0);
        assert_eq!(skills.keeper_reflex_bonus(), 0.0);
    }

    #[test]
    fn each_skill_changes_its_effect() {
        let one = |skill| PlayerSkills::empty().with(skill);
        assert!(one(PlayerSkill::IncisivePass).pass_error_scale(true) < 1.0);
        assert_eq!(one(PlayerSkill::IncisivePass).pass_error_scale(false), 1.0);
        assert!(one(PlayerSkill::FinesseShot).shot_spread_scale() < 1.0);
        assert!(one(PlayerSkill::Trivela).trivela_spin(-1.0, 1.0) < 0.0);
        assert!(one(PlayerSkill::Trivela).trivela_spin(1.0, 1.0) > 0.0);
        assert!(one(PlayerSkill::Anticipation).anticipation_bonus() > 0.0);
        assert!(one(PlayerSkill::Anticipation).mark_reaction_bonus() > 0.0);
        assert!(one(PlayerSkill::Anticipation).intercept_reach_bonus() > 0.0);
        assert!(one(PlayerSkill::FirstTouch).first_touch_skill() > 0.0);
        assert!(one(PlayerSkill::ManMarking).mark_gap_scale() < 1.0);
        assert!(one(PlayerSkill::Heading).aerial_skill_bonus() > 0.0);
        assert!(one(PlayerSkill::SprintSpeed).speed_scale() > 1.0);
        assert!(one(PlayerSkill::SprintSpeed).acceleration_scale() > 1.0);
        assert!(one(PlayerSkill::Strength).shield_balance_bonus() > 0.0);
        assert!(one(PlayerSkill::Strength).shield_radius_bonus() > 0.0);
        assert!(one(PlayerSkill::Leader).leader_aura(3.0) > 0.0);
        assert_eq!(one(PlayerSkill::Leader).leader_aura(30.0), 0.0);
        assert!(one(PlayerSkill::PenaltySpecialist).penalty_spread_scale() < 1.0);
        assert!(one(PlayerSkill::PenaltySpecialist).penalty_goal_bonus() > 0.0);
        assert!(one(PlayerSkill::PenaltySpecialist).penalty_on_target_bonus() > 0.0);
        assert!(one(PlayerSkill::GkReflexes).keeper_reflex_bonus() > 0.0);
        assert!(one(PlayerSkill::GkReflexes).keeper_reach_bonus() > 0.0);
        assert!(one(PlayerSkill::GkReflexes).keeper_penalty_bonus() > 0.0);
    }

    #[test]
    fn pes_attributes_move_their_factors() {
        let good = PesAttributes {
            form: 8,
            injury_resistance: 3,
            weak_foot_accuracy: 4,
            ..PesAttributes::default()
        };
        let bad = PesAttributes {
            form: 1,
            injury_resistance: 1,
            weak_foot_accuracy: 1,
            ..PesAttributes::default()
        };
        assert!(good.form_factor() < bad.form_factor());
        assert!(good.injury_resistance_factor() < bad.injury_resistance_factor());
        assert!(good.weak_foot_factor() < bad.weak_foot_factor());
    }

    #[test]
    fn skill_usage_counts_per_skill() {
        let mut usage = SkillUsage::default();
        assert_eq!(usage.total(), 0);
        usage.record(PlayerSkill::Trivela);
        usage.record(PlayerSkill::Trivela);
        usage.record(PlayerSkill::Leader);
        assert_eq!(usage.count(PlayerSkill::Trivela), 2);
        assert_eq!(usage.count(PlayerSkill::Leader), 1);
        assert_eq!(usage.count(PlayerSkill::Heading), 0);
        assert_eq!(usage.total(), 3);
        assert_eq!(usage.counts()[PlayerSkill::Trivela.index()], 2);
    }
}
