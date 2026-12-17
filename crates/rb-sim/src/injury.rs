//! Lesiones persistentes de competición y carrera.
//!
//! El motor de partido marca la lesión del jugador en cancha
//! ([`crate::player::MatchPlayer::injury`]) y deja constancia de ella en el
//! parte médico del partido. [`InjuryList`] es el estado que sobrevive entre
//! partidos: guarda el tipo de lesión, los partidos de baja que le quedan y la
//! recuperación. La app/UI lo guarda y lo vuelve a cargar con
//! [`InjuryList::entries`] / [`InjuryList::from_entries`], sin depender de un
//! formato de archivo propio de la simulación.
//!
//! Flujo típico de una carrera:
//!
//! 1. antes del partido: `engine.set_injury_list(list.clone())` y
//!    `list.is_available(player)` para armar la convocatoria;
//! 2. al terminar: `list.advance_match()` descuenta un partido a las bajas
//!    previas y después se suman las lesiones nuevas con
//!    `engine.post_match_injury_list()`;
//! 3. se guarda `entries()` en el archivo de la carrera.

use rb_data::{PlayerId, TeamId};

/// Gravedad de una lesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InjuryKind {
    /// Molestia o contractura: el jugador sigue disponible pero mermado.
    Minor,
    /// Lesión seria: parte médico y sustitución forzada.
    Serious,
}

impl InjuryKind {
    pub fn label(self) -> &'static str {
        match self {
            InjuryKind::Minor => "leve",
            InjuryKind::Serious => "grave",
        }
    }

    /// Partidos de baja típicos (mínimo, máximo) según la gravedad.
    pub fn matches_out_range(self) -> (u8, u8) {
        match self {
            InjuryKind::Minor => (1, 2),
            InjuryKind::Serious => (3, 8),
        }
    }

    /// Partidos de baja que le tocan a esta lesión según una tirada 0..1.
    pub fn matches_out(self, roll: f32) -> u8 {
        let (min, max) = self.matches_out_range();
        let roll = roll.clamp(0.0, 1.0);
        (min as f32 + (max - min) as f32 * roll).round() as u8
    }

    /// La lesión grave obliga a salir del partido.
    pub fn forces_substitution(self) -> bool {
        self == InjuryKind::Serious
    }
}

/// Tipo de partido: las lesiones son raras en amistoso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MatchKind {
    /// Amistoso: riesgo de lesión muy reducido.
    Friendly,
    /// Competición/carrera: riesgo normal.
    #[default]
    Competitive,
}

impl MatchKind {
    /// Factor que multiplica la probabilidad de lesión.
    pub fn injury_risk_factor(self) -> f32 {
        match self {
            MatchKind::Friendly => 0.20,
            MatchKind::Competitive => 1.0,
        }
    }
}

/// Factor de riesgo de lesión por fatiga y resistencia.
///
/// Un jugador fundido se lesiona más (el músculo no tiene margen para frenar,
/// girar o estirarse) y el de resistencia baja aguanta peor el mismo cansancio.
/// Fresco el factor es 1: no cambia el riesgo. Acotado para no romper el partido.
pub fn fatigue_injury_factor(stamina: f32, endurance: u8) -> f32 {
    let fatigue = (1.0 - stamina.clamp(0.0, 1.0)).powi(2);
    let susceptibility = 0.55 + (1.0 - crate::fitness::endurance01(endurance)) * 0.9;
    1.0 + fatigue * susceptibility
}

/// Una lesión en curso de un jugador.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InjuryRecord {
    pub player: PlayerId,
    /// Equipo del jugador al producirse la lesión (si se conoce).
    pub team: Option<TeamId>,
    pub kind: InjuryKind,
    /// Partidos de baja totales que le corresponden a la lesión.
    pub matches_out: u8,
    /// Partidos de baja que todavía le faltan cumplir.
    pub matches_remaining: u8,
    /// Minuto del partido en que se produjo (0 para lesiones previas).
    pub minute: f32,
}

impl InjuryRecord {
    pub fn new(player: PlayerId, team: Option<TeamId>, kind: InjuryKind, matches_out: u8) -> Self {
        Self {
            player,
            team,
            kind,
            matches_out: matches_out.max(1),
            matches_remaining: matches_out.max(1),
            minute: 0.0,
        }
    }

    pub fn with_minute(mut self, minute: f32) -> Self {
        self.minute = minute;
        self
    }

    /// Ya cumplió la baja: no cuenta como lesionado, aunque el registro siga
    /// en la lista hasta el próximo [`InjuryList::advance_match`].
    pub fn is_healed(&self) -> bool {
        self.matches_remaining == 0
    }
}

/// Fila plana del parte médico: lo que la UI guarda y vuelve a cargar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InjuryEntry {
    pub player: u32,
    pub team: Option<u32>,
    pub serious: bool,
    pub matches_out: u8,
    pub matches_remaining: u8,
}

/// Parte médico persistente entre partidos.
///
/// Invariantes: los registros están ordenados por [`PlayerId`] y hay como mucho
/// uno por jugador (el peor: la lesión más grave o la de más partidos de baja).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InjuryList {
    records: Vec<InjuryRecord>,
}

impl InjuryList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Registros en orden de [`PlayerId`] (determinista).
    pub fn records(&self) -> &[InjuryRecord] {
        &self.records
    }

    /// Jugadores que siguen de baja, en orden de id.
    pub fn injured_players(&self) -> Vec<PlayerId> {
        self.records
            .iter()
            .filter(|record| !record.is_healed())
            .map(|record| record.player)
            .collect()
    }

    pub fn record(&self, player: PlayerId) -> Option<&InjuryRecord> {
        self.records.iter().find(|record| record.player == player)
    }

    /// ¿Puede jugar? (sin lesión, o con la baja ya cumplida)
    pub fn is_available(&self, player: PlayerId) -> bool {
        self.record(player).map(|r| r.is_healed()).unwrap_or(true)
    }

    /// Partidos de baja que le quedan (0 si está disponible).
    pub fn matches_remaining(&self, player: PlayerId) -> u8 {
        self.record(player).map(|r| r.matches_remaining).unwrap_or(0)
    }

    /// Suma una lesión. Si el jugador ya estaba lesionado se conserva la peor:
    /// la más grave o la de más partidos de baja. Devuelve el registro final.
    pub fn register(&mut self, injury: InjuryRecord) -> InjuryRecord {
        if let Some(existing) = self
            .records
            .iter_mut()
            .find(|record| record.player == injury.player)
        {
            if injury.kind > existing.kind || injury.matches_remaining > existing.matches_remaining {
                existing.kind = existing.kind.max(injury.kind);
                existing.matches_out = existing.matches_out.max(injury.matches_out);
                existing.matches_remaining = existing.matches_remaining.max(injury.matches_remaining);
                if existing.team.is_none() {
                    existing.team = injury.team;
                }
                existing.minute = existing.minute.max(injury.minute);
            }
            return *existing;
        }
        self.records.push(injury);
        self.records.sort_by_key(|record| record.player);
        injury
    }

    /// Da de alta a un jugador (alta médica anticipada). Devuelve el registro
    /// quitado.
    pub fn heal(&mut self, player: PlayerId) -> Option<InjuryRecord> {
        let index = self.records.iter().position(|r| r.player == player)?;
        Some(self.records.remove(index))
    }

    /// Avanza un partido disputado: descuenta uno a cada baja en curso y quita
    /// de la lista a los que ya cumplieron. Devuelve los jugadores dados de
    /// alta en orden de id.
    ///
    /// Se llama una vez por partido, antes de registrar las lesiones nuevas de
    /// ese partido: una lesión recién producida no se descuenta en el mismo
    /// partido en que ocurrió.
    pub fn advance_match(&mut self) -> Vec<PlayerId> {
        let mut healed = Vec::new();
        for record in self.records.iter_mut() {
            if record.matches_remaining > 0 {
                record.matches_remaining -= 1;
            }
            if record.matches_remaining == 0 {
                healed.push(record.player);
            }
        }
        self.records.retain(|record| record.matches_remaining > 0);
        healed
    }

    /// Filas planas para guardar en el archivo de carrera.
    pub fn entries(&self) -> Vec<InjuryEntry> {
        self.records
            .iter()
            .map(|record| InjuryEntry {
                player: record.player.0,
                team: record.team.map(|team| team.0),
                serious: record.kind == InjuryKind::Serious,
                matches_out: record.matches_out,
                matches_remaining: record.matches_remaining,
            })
            .collect()
    }

    /// Reconstruye el parte médico desde las filas guardadas. Ignora filas
    /// repetidas (se queda con la peor) y entradas inválidas.
    pub fn from_entries(entries: &[InjuryEntry]) -> Self {
        let mut list = InjuryList::new();
        for entry in entries {
            if entry.matches_remaining == 0 {
                continue;
            }
            let kind = if entry.serious {
                InjuryKind::Serious
            } else {
                InjuryKind::Minor
            };
            let matches_out = entry.matches_out.max(entry.matches_remaining);
            list.register(InjuryRecord {
                player: PlayerId(entry.player),
                team: entry.team.map(TeamId),
                kind,
                matches_out,
                matches_remaining: entry.matches_remaining,
                minute: 0.0,
            });
        }
        list
    }

    /// Une otro parte médico (por ejemplo el de varios planteles) conservando
    /// la peor lesión de cada jugador.
    pub fn merge(&mut self, other: &InjuryList) {
        for record in &other.records {
            self.register(*record);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(player: u32, kind: InjuryKind, matches: u8) -> InjuryRecord {
        InjuryRecord::new(PlayerId(player), None, kind, matches)
    }

    #[test]
    fn an_injury_lasts_n_matches_and_then_heals() {
        let mut list = InjuryList::new();
        list.register(record(7, InjuryKind::Serious, 3));
        assert!(!list.is_available(PlayerId(7)));
        assert_eq!(list.matches_remaining(PlayerId(7)), 3);

        let healed_first = list.advance_match();
        assert!(healed_first.is_empty());
        assert_eq!(list.matches_remaining(PlayerId(7)), 2);

        list.advance_match();
        assert_eq!(list.matches_remaining(PlayerId(7)), 1);

        let healed = list.advance_match();
        assert_eq!(healed, vec![PlayerId(7)]);
        assert!(list.is_available(PlayerId(7)));
        assert!(list.is_empty(), "el alta lo quita del parte médico");
    }

    #[test]
    fn serious_injuries_last_longer_than_minor_ones() {
        let (min_minor, max_minor) = InjuryKind::Minor.matches_out_range();
        let (min_serious, _) = InjuryKind::Serious.matches_out_range();
        assert!(max_minor < min_serious);
        assert_eq!(InjuryKind::Minor.matches_out(0.0), min_minor);
        assert_eq!(InjuryKind::Minor.matches_out(1.0), max_minor);
        assert!(InjuryKind::Serious.forces_substitution());
        assert!(!InjuryKind::Minor.forces_substitution());
    }

    #[test]
    fn injury_entries_round_trip_for_saving() {
        let mut list = InjuryList::new();
        list.register(record(3, InjuryKind::Minor, 2));
        list.register(InjuryRecord::new(
            PlayerId(9),
            Some(TeamId(4)),
            InjuryKind::Serious,
            6,
        ));
        list.advance_match();
        let entries = list.entries();
        let loaded = InjuryList::from_entries(&entries);
        assert_eq!(loaded, list);
        assert_eq!(loaded.matches_remaining(PlayerId(9)), 5);
        assert_eq!(loaded.record(PlayerId(9)).unwrap().team, Some(TeamId(4)));
    }

    #[test]
    fn a_worse_injury_replaces_the_existing_one() {
        let mut list = InjuryList::new();
        list.register(record(2, InjuryKind::Minor, 1));
        list.register(record(2, InjuryKind::Serious, 5));
        assert_eq!(list.len(), 1);
        let record = list.record(PlayerId(2)).unwrap();
        assert_eq!(record.kind, InjuryKind::Serious);
        assert_eq!(record.matches_remaining, 5);
        // Una lesión más corta no acorta la baja en curso.
        list.register(record2(2, InjuryKind::Minor, 1));
        assert_eq!(list.matches_remaining(PlayerId(2)), 5);
    }

    fn record2(player: u32, kind: InjuryKind, matches: u8) -> InjuryRecord {
        record(player, kind, matches)
    }

    #[test]
    fn injuries_are_rarer_in_a_friendly() {
        let friendly = MatchKind::Friendly.injury_risk_factor();
        let competitive = MatchKind::Competitive.injury_risk_factor();
        assert!(friendly < competitive * 0.25);
        assert_eq!(MatchKind::default(), MatchKind::Competitive);
    }

    #[test]
    fn a_tired_player_is_more_injury_prone_and_endurance_helps() {
        // Fresco no cambia el riesgo.
        assert_eq!(fatigue_injury_factor(1.0, 50), 1.0);
        // Fundido el riesgo sube.
        let tired = fatigue_injury_factor(0.1, 50);
        assert!(tired > 1.3, "cansado: {tired}");
        // Misma fatiga: el de resistencia baja se lesiona más que el resistente.
        let weak = fatigue_injury_factor(0.1, 20);
        let durable = fatigue_injury_factor(0.1, 90);
        assert!(weak > durable * 1.2, "{weak} vs {durable}");
        // Acotado: no dispara el riesgo.
        assert!(fatigue_injury_factor(0.0, 1) < 3.0);
    }

    #[test]
    fn from_entries_ignores_healed_and_duplicate_rows() {
        let entries = vec![
            InjuryEntry {
                player: 1,
                team: None,
                serious: false,
                matches_out: 2,
                matches_remaining: 1,
            },
            InjuryEntry {
                player: 1,
                team: None,
                serious: true,
                matches_out: 4,
                matches_remaining: 3,
            },
            InjuryEntry {
                player: 5,
                team: None,
                serious: false,
                matches_out: 1,
                matches_remaining: 0,
            },
        ];
        let list = InjuryList::from_entries(&entries);
        assert_eq!(list.len(), 1);
        assert_eq!(list.record(PlayerId(1)).unwrap().kind, InjuryKind::Serious);
        assert_eq!(list.matches_remaining(PlayerId(1)), 3);
    }
}
