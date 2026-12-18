//! Operaciones de edición sobre [`World`] y catálogos de valores editables.
//!
//! Todo cambio del editor pasa por acá: la UI solo arma los menús y el
//! frontend de consola o ventana ejecuta las mismas operaciones.

use rb_data::{
    Attributes, Competition, CompetitionId, CompetitionKind, CompetitionRules, Foot, Player,
    PlayerId, Position, TeamId, World,
};

/// Todas las posiciones, en orden de cancha.
pub const POSITIONS: [Position; 13] = [
    Position::Gk,
    Position::Cb,
    Position::Lb,
    Position::Rb,
    Position::Dmf,
    Position::Cmf,
    Position::Lmf,
    Position::Rmf,
    Position::Amf,
    Position::Lwf,
    Position::Rwf,
    Position::Ss,
    Position::Cf,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeKind {
    Pace,
    Acceleration,
    Shooting,
    Finishing,
    Passing,
    Vision,
    Dribbling,
    BallControl,
    Defending,
    Tackling,
    Physical,
    Stamina,
    GkReflexes,
    GkHandling,
}

/// Los 14 atributos editables, en orden estable para menús.
pub const ATTRIBUTES: [AttributeKind; 14] = [
    AttributeKind::Pace,
    AttributeKind::Acceleration,
    AttributeKind::Shooting,
    AttributeKind::Finishing,
    AttributeKind::Passing,
    AttributeKind::Vision,
    AttributeKind::Dribbling,
    AttributeKind::BallControl,
    AttributeKind::Defending,
    AttributeKind::Tackling,
    AttributeKind::Physical,
    AttributeKind::Stamina,
    AttributeKind::GkReflexes,
    AttributeKind::GkHandling,
];

impl AttributeKind {
    pub fn label(self) -> &'static str {
        match self {
            AttributeKind::Pace => "Ritmo",
            AttributeKind::Acceleration => "Aceleración",
            AttributeKind::Shooting => "Remate",
            AttributeKind::Finishing => "Definición",
            AttributeKind::Passing => "Pase",
            AttributeKind::Vision => "Visión",
            AttributeKind::Dribbling => "Gambeta",
            AttributeKind::BallControl => "Control",
            AttributeKind::Defending => "Defensa",
            AttributeKind::Tackling => "Quite",
            AttributeKind::Physical => "Físico",
            AttributeKind::Stamina => "Resistencia",
            AttributeKind::GkReflexes => "Reflejos (GK)",
            AttributeKind::GkHandling => "Manos (GK)",
        }
    }

    /// Clave estable de guardado (no se traduce nunca).
    pub fn key(self) -> &'static str {
        match self {
            AttributeKind::Pace => "pace",
            AttributeKind::Acceleration => "acceleration",
            AttributeKind::Shooting => "shooting",
            AttributeKind::Finishing => "finishing",
            AttributeKind::Passing => "passing",
            AttributeKind::Vision => "vision",
            AttributeKind::Dribbling => "dribbling",
            AttributeKind::BallControl => "ball_control",
            AttributeKind::Defending => "defending",
            AttributeKind::Tackling => "tackling",
            AttributeKind::Physical => "physical",
            AttributeKind::Stamina => "stamina",
            AttributeKind::GkReflexes => "gk_reflexes",
            AttributeKind::GkHandling => "gk_handling",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        ATTRIBUTES.iter().copied().find(|kind| kind.key() == key)
    }

    pub fn get(self, attributes: &Attributes) -> u8 {
        match self {
            AttributeKind::Pace => attributes.pace,
            AttributeKind::Acceleration => attributes.acceleration,
            AttributeKind::Shooting => attributes.shooting,
            AttributeKind::Finishing => attributes.finishing,
            AttributeKind::Passing => attributes.passing,
            AttributeKind::Vision => attributes.vision,
            AttributeKind::Dribbling => attributes.dribbling,
            AttributeKind::BallControl => attributes.ball_control,
            AttributeKind::Defending => attributes.defending,
            AttributeKind::Tackling => attributes.tackling,
            AttributeKind::Physical => attributes.physical,
            AttributeKind::Stamina => attributes.stamina,
            AttributeKind::GkReflexes => attributes.gk_reflexes,
            AttributeKind::GkHandling => attributes.gk_handling,
        }
    }

    pub fn set(self, attributes: &mut Attributes, value: u8) {
        match self {
            AttributeKind::Pace => attributes.pace = value,
            AttributeKind::Acceleration => attributes.acceleration = value,
            AttributeKind::Shooting => attributes.shooting = value,
            AttributeKind::Finishing => attributes.finishing = value,
            AttributeKind::Passing => attributes.passing = value,
            AttributeKind::Vision => attributes.vision = value,
            AttributeKind::Dribbling => attributes.dribbling = value,
            AttributeKind::BallControl => attributes.ball_control = value,
            AttributeKind::Defending => attributes.defending = value,
            AttributeKind::Tackling => attributes.tackling = value,
            AttributeKind::Physical => attributes.physical = value,
            AttributeKind::Stamina => attributes.stamina = value,
            AttributeKind::GkReflexes => attributes.gk_reflexes = value,
            AttributeKind::GkHandling => attributes.gk_handling = value,
        }
    }
}

/// Opciones legibles para prompts de elección.
pub fn position_options() -> Vec<String> {
    POSITIONS.iter().map(|p| p.short().to_string()).collect()
}

pub fn foot_options() -> Vec<String> {
    vec!["Derecho".into(), "Izquierdo".into(), "Ambos".into()]
}

pub fn competition_kind_options() -> Vec<String> {
    competition_kinds()
        .iter()
        .map(|k| k.label().to_string())
        .collect()
}

pub fn competition_kinds() -> [CompetitionKind; 6] {
    [
        CompetitionKind::League,
        CompetitionKind::Cup,
        CompetitionKind::GroupsAndKnockout,
        CompetitionKind::SuperCup,
        CompetitionKind::Friendly,
        CompetitionKind::Custom,
    ]
}

pub fn foot_from_index(index: usize) -> Foot {
    match index {
        1 => Foot::Left,
        2 => Foot::Both,
        _ => Foot::Right,
    }
}

pub fn foot_index(foot: Foot) -> usize {
    match foot {
        Foot::Right => 0,
        Foot::Left => 1,
        Foot::Both => 2,
    }
}

/// Valida y normaliza un color `#RRGGBB` (acepta sin `#`).
pub fn parse_color(raw: &str) -> Result<String, String> {
    let text = raw.trim().trim_start_matches('#');
    if text.len() != 6 || !text.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("«{raw}» no es un color #RRGGBB"));
    }
    Ok(format!("#{}", text.to_uppercase()))
}

/// Editor con operaciones de alto nivel sobre un mundo.
pub struct Editor<'w> {
    pub world: &'w mut World,
}

impl<'w> Editor<'w> {
    pub fn new(world: &'w mut World) -> Self {
        Self { world }
    }

    pub fn create_team(&mut self, name: &str) -> TeamId {
        let name = name.trim();
        let name = if name.is_empty() {
            "Equipo nuevo"
        } else {
            name
        };
        let id = self.world.create_team(name);
        if let Some(team) = self.world.team_mut(id) {
            let short: String = team
                .short_name
                .chars()
                .filter(|c| c.is_alphanumeric())
                .take(3)
                .collect::<String>()
                .to_uppercase();
            team.short_name = if short.is_empty() {
                format!("EQ{}", id.0)
            } else {
                short.clone()
            };
            team.code = format!("{short}.");
            team.country = "Sin país".into();
            team.city = "Sin ciudad".into();
            team.stadium = "Estadio nuevo".into();
            team.budget = 10_000;
            team.reputation = 50;
        }
        id
    }

    pub fn delete_team(&mut self, team: TeamId) -> bool {
        self.world.remove_team(team).is_some()
    }

    /// Crea un jugador con valores razonables y lo suma al plantel indicado.
    pub fn create_player(
        &mut self,
        team: Option<TeamId>,
        name: &str,
        position: Position,
    ) -> PlayerId {
        let name = name.trim();
        let name = if name.is_empty() {
            "Jugador nuevo"
        } else {
            name
        };
        let number = match team {
            Some(team_id) => {
                let squad = self
                    .world
                    .team(team_id)
                    .map(|t| t.squad.clone())
                    .unwrap_or_default();
                squad
                    .iter()
                    .filter_map(|p| self.world.player(*p))
                    .map(|p| p.number)
                    .max()
                    .unwrap_or(0)
                    + 1
            }
            None => 1,
        };
        let nationality = team
            .and_then(|t| self.world.team(t))
            .map(|t| t.country.clone())
            .unwrap_or_else(|| "Sin país".into());
        let shirt_name: String = name
            .split_whitespace()
            .last()
            .unwrap_or(name)
            .chars()
            .take(12)
            .collect::<String>()
            .to_uppercase();
        let player = Player {
            id: PlayerId(0),
            name: name.to_string(),
            shirt_name,
            number,
            position,
            secondary_positions: Vec::new(),
            age: 24,
            nationality,
            foot: Foot::Right,
            height_cm: 180,
            weight_kg: 75,
            attributes: Attributes::default(),
            team,
            condition: 100,
            form: 0,
        };
        self.world.add_player(player)
    }

    pub fn delete_player(&mut self, player: PlayerId) -> bool {
        self.world.remove_player(player).is_some()
    }

    pub fn transfer(&mut self, player: PlayerId, to: Option<TeamId>) -> Result<(), String> {
        self.world.transfer_player(player, to)
    }

    /// Crea una competición vacía con reglas acordes al tipo.
    pub fn create_competition(&mut self, name: &str, kind: CompetitionKind) -> CompetitionId {
        let id = self.world.alloc_competition_id();
        let mut competition = Competition::empty(id);
        let name = name.trim();
        competition.name = if name.is_empty() {
            format!("Competición {}", id.0)
        } else {
            name.to_string()
        };
        competition.short_name = competition
            .name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(4)
            .collect::<String>()
            .to_uppercase();
        competition.kind = kind;
        competition.rules = match kind {
            CompetitionKind::Cup | CompetitionKind::GroupsAndKnockout => CompetitionRules::cup(),
            _ => CompetitionRules::standard(),
        };
        competition.format.legs = if kind == CompetitionKind::League {
            2
        } else {
            1
        };
        self.world.add_competition(competition)
    }

    pub fn delete_competition(&mut self, competition: CompetitionId) -> bool {
        self.world.remove_competition(competition).is_some()
    }

    pub fn validate(&self) -> Vec<String> {
        self.world.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_team_fills_defaults() {
        let mut world = World::sample();
        let before = world.teams.len();
        let id = Editor::new(&mut world).create_team("Club de Prueba");
        assert_eq!(world.teams.len(), before + 1);
        let team = world.team(id).unwrap();
        assert_eq!(team.name, "Club de Prueba");
        assert!(!team.code.is_empty());
        assert!(team.short_name.len() <= 3);
    }

    #[test]
    fn create_player_joins_squad_and_numbers() {
        let mut world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        let first = Editor::new(&mut world).create_player(Some(team), "Juan Pérez", Position::Cf);
        let second = Editor::new(&mut world).create_player(Some(team), "Otro Más", Position::Cb);
        assert_eq!(world.player(first).unwrap().team, Some(team));
        assert!(world.team(team).unwrap().squad.contains(&first));
        assert_ne!(
            world.player(first).unwrap().number,
            world.player(second).unwrap().number
        );
        assert_eq!(world.player(first).unwrap().shirt_name, "PÉREZ");
    }

    #[test]
    fn delete_team_releases_players_and_competitions() {
        let mut world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        assert!(Editor::new(&mut world).delete_team(team));
        assert!(world.team(team).is_none());
        assert!(world.players.values().all(|p| p.team != Some(team)));
        assert!(world
            .competitions
            .values()
            .all(|c| !c.teams.contains(&team)));
    }

    #[test]
    fn create_and_delete_competition() {
        let mut world = World::sample();
        let id = Editor::new(&mut world).create_competition("Copa Nueva", CompetitionKind::Cup);
        let comp = world.competition(id).unwrap();
        assert_eq!(comp.name, "Copa Nueva");
        assert!(comp.rules.extra_time);
        assert_eq!(comp.format.legs, 1);
        assert!(Editor::new(&mut world).delete_competition(id));
        assert!(world.competition(id).is_none());
    }

    #[test]
    fn color_parsing() {
        assert_eq!(parse_color("#ff8800").unwrap(), "#FF8800");
        assert_eq!(parse_color("00AA00").unwrap(), "#00AA00");
        assert!(parse_color("#12345").is_err());
        assert!(parse_color("#GGGGGG").is_err());
    }

    #[test]
    fn attribute_get_set_roundtrip() {
        let mut attributes = Attributes::default();
        for kind in ATTRIBUTES {
            let old = kind.get(&attributes);
            kind.set(&mut attributes, old.saturating_add(1).min(99));
            assert_eq!(kind.get(&attributes), old.saturating_add(1).min(99));
        }
    }

    #[test]
    fn position_and_foot_options_align() {
        assert_eq!(position_options().len(), POSITIONS.len());
        assert_eq!(POSITIONS[0], Position::Gk);
        assert_eq!(foot_from_index(foot_index(Foot::Both)), Foot::Both);
    }
}
