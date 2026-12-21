//! Modelo de dominio del juego.

use std::fmt;

use crate::formation::FormationContexts;
use crate::kit::TeamKits;
use crate::stadium::Stadium;

macro_rules! define_id {
    ($name:ident) => {
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u32);

        impl $name {
            pub const INVALID: $name = $name(u32::MAX);
            pub fn raw(self) -> u32 {
                self.0
            }
            pub fn is_valid(self) -> bool {
                self != Self::INVALID
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}#{}", stringify!($name), self.0)
            }
        }
    };
}

define_id!(TeamId);
define_id!(PlayerId);
define_id!(CompetitionId);

crate::impl_json_id!(TeamId);
crate::impl_json_id!(PlayerId);
crate::impl_json_id!(CompetitionId);

/// Posición específica en la cancha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Position {
    Gk,
    Cb,
    Lb,
    Rb,
    Dmf,
    Cmf,
    Lmf,
    Rmf,
    Amf,
    Lwf,
    Rwf,
    Ss,
    Cf,
}

crate::impl_json_enum!(Position {
    Gk, Cb, Lb, Rb, Dmf, Cmf, Lmf, Rmf, Amf, Lwf, Rwf, Ss, Cf
});

impl Position {
    /// Todas las posiciones en el orden de los códigos del editor (0..12).
    pub const ALL: [Position; 13] = [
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

    /// Código numérico usado por el editor y por los archivos de datos.
    pub fn index(self) -> u8 {
        Self::ALL
            .iter()
            .position(|position| *position == self)
            .unwrap_or(5) as u8
    }

    pub fn from_index(index: u8) -> Position {
        Self::ALL[(index as usize).min(Self::ALL.len() - 1)]
    }

    pub fn short(self) -> &'static str {
        match self {
            Position::Gk => "GK",
            Position::Cb => "CB",
            Position::Lb => "LB",
            Position::Rb => "RB",
            Position::Dmf => "DMF",
            Position::Cmf => "CMF",
            Position::Lmf => "LMF",
            Position::Rmf => "RMF",
            Position::Amf => "AMF",
            Position::Lwf => "LWF",
            Position::Rwf => "RWF",
            Position::Ss => "SS",
            Position::Cf => "CF",
        }
    }

    pub fn is_goalkeeper(self) -> bool {
        self == Position::Gk
    }

    pub fn is_defender(self) -> bool {
        matches!(self, Position::Cb | Position::Lb | Position::Rb)
    }

    pub fn is_midfielder(self) -> bool {
        matches!(
            self,
            Position::Dmf | Position::Cmf | Position::Lmf | Position::Rmf | Position::Amf
        )
    }

    pub fn is_forward(self) -> bool {
        matches!(
            self,
            Position::Lwf | Position::Rwf | Position::Ss | Position::Cf
        )
    }

    pub fn line(self) -> PositionLine {
        if self.is_goalkeeper() {
            PositionLine::Goalkeeper
        } else if self.is_defender() {
            PositionLine::Defense
        } else if self.is_midfielder() {
            PositionLine::Midfield
        } else {
            PositionLine::Attack
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionLine {
    Goalkeeper,
    Defense,
    Midfield,
    Attack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foot {
    Left,
    Right,
    Both,
}

crate::impl_json_enum!(Foot { Left, Right, Both });

/// Atributos 1..99. Cualquiera se puede editar desde el editor del juego.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attributes {
    pub pace: u8,
    pub acceleration: u8,
    pub shooting: u8,
    pub finishing: u8,
    pub passing: u8,
    pub vision: u8,
    pub dribbling: u8,
    pub ball_control: u8,
    pub defending: u8,
    pub tackling: u8,
    pub physical: u8,
    pub stamina: u8,
    pub gk_reflexes: u8,
    pub gk_handling: u8,
}

crate::impl_json_struct!(Attributes {
    pace,
    acceleration,
    shooting,
    finishing,
    passing,
    vision,
    dribbling,
    ball_control,
    defending,
    tackling,
    physical,
    stamina,
    gk_reflexes,
    gk_handling,
});

impl Default for Attributes {
    fn default() -> Self {
        Self {
            pace: 60,
            acceleration: 60,
            shooting: 60,
            finishing: 60,
            passing: 60,
            vision: 60,
            dribbling: 60,
            ball_control: 60,
            defending: 60,
            tackling: 60,
            physical: 60,
            stamina: 60,
            gk_reflexes: 60,
            gk_handling: 60,
        }
    }
}

impl Attributes {
    /// Suma (o resta) `delta` a todos los atributos, con tope 1..99.
    pub fn adjust(&mut self, delta: i32) {
        if delta == 0 {
            return;
        }
        let a = |value: u8| (value as i32 + delta).clamp(1, 99) as u8;
        self.pace = a(self.pace);
        self.acceleration = a(self.acceleration);
        self.shooting = a(self.shooting);
        self.finishing = a(self.finishing);
        self.passing = a(self.passing);
        self.vision = a(self.vision);
        self.dribbling = a(self.dribbling);
        self.ball_control = a(self.ball_control);
        self.defending = a(self.defending);
        self.tackling = a(self.tackling);
        self.physical = a(self.physical);
        self.stamina = a(self.stamina);
        self.gk_reflexes = a(self.gk_reflexes);
        self.gk_handling = a(self.gk_handling);
    }

    pub fn weighted_overall(&self, position: Position) -> u8 {
        let v = |x: u8| x as f32;
        let score = match position {
            Position::Gk => {
                v(self.gk_reflexes) * 0.40
                    + v(self.gk_handling) * 0.30
                    + v(self.physical) * 0.10
                    + v(self.vision) * 0.10
                    + v(self.acceleration) * 0.10
            }
            p if p.is_defender() => {
                v(self.defending) * 0.30
                    + v(self.tackling) * 0.15
                    + v(self.physical) * 0.15
                    + v(self.pace) * 0.15
                    + v(self.passing) * 0.10
                    + v(self.stamina) * 0.10
                    + v(self.ball_control) * 0.05
            }
            p if p.is_midfielder() => {
                v(self.passing) * 0.25
                    + v(self.vision) * 0.15
                    + v(self.dribbling) * 0.15
                    + v(self.ball_control) * 0.10
                    + v(self.stamina) * 0.15
                    + v(self.defending) * 0.10
                    + v(self.physical) * 0.10
            }
            _ => {
                v(self.shooting) * 0.25
                    + v(self.finishing) * 0.20
                    + v(self.dribbling) * 0.20
                    + v(self.pace) * 0.15
                    + v(self.acceleration) * 0.10
                    + v(self.physical) * 0.05
                    + v(self.vision) * 0.05
            }
        };
        score.round().clamp(1.0, 99.0) as u8
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub shirt_name: String,
    pub number: u8,
    pub position: Position,
    pub secondary_positions: Vec<Position>,
    pub age: u8,
    pub nationality: String,
    pub foot: Foot,
    pub height_cm: u16,
    pub weight_kg: u8,
    pub attributes: Attributes,
    pub team: Option<TeamId>,
    /// 0..100
    pub condition: u8,
    /// -5..5
    pub form: i8,
}

impl crate::jsonable::Jsonable for Player {
    fn to_json(&self) -> crate::jsonable::Json {
        let mut fields: Vec<(String, crate::jsonable::Json)> = vec![
            ("id".to_string(), self.id.to_json()),
            ("name".to_string(), self.name.to_json()),
            ("shirt_name".to_string(), self.shirt_name.to_json()),
            ("number".to_string(), self.number.to_json()),
            ("position".to_string(), self.position.to_json()),
        ];
        // Campo opcional: los guardados viejos no lo tienen y significan
        // "sin posiciones secundarias". Si no hay ninguna no se escribe, así
        // el JSON de un jugador sin posiciones múltiples queda igual que antes.
        if !self.secondary_positions.is_empty() {
            fields.push((
                "secondary_positions".to_string(),
                self.secondary_positions.to_json(),
            ));
        }
        fields.extend([
            ("age".to_string(), self.age.to_json()),
            ("nationality".to_string(), self.nationality.to_json()),
            ("foot".to_string(), self.foot.to_json()),
            ("height_cm".to_string(), self.height_cm.to_json()),
            ("weight_kg".to_string(), self.weight_kg.to_json()),
            ("attributes".to_string(), self.attributes.to_json()),
            ("team".to_string(), self.team.to_json()),
            ("condition".to_string(), self.condition.to_json()),
            ("form".to_string(), self.form.to_json()),
        ]);
        crate::jsonable::Json::Obj(fields)
    }

    fn from_json(j: &crate::jsonable::Json) -> Result<Self, String> {
        use crate::jsonable::{field, field_or};
        Ok(Self {
            id: PlayerId::from_json(field(j, "id")?)?,
            name: String::from_json(field(j, "name")?)?,
            shirt_name: String::from_json(field(j, "shirt_name")?)?,
            number: u8::from_json(field(j, "number")?)?,
            position: Position::from_json(field(j, "position")?)?,
            // Compatibilidad con guardados viejos: faltante = vacío.
            secondary_positions: field_or(j, "secondary_positions", Vec::<Position>::new())?,
            age: u8::from_json(field(j, "age")?)?,
            nationality: String::from_json(field(j, "nationality")?)?,
            foot: Foot::from_json(field(j, "foot")?)?,
            height_cm: u16::from_json(field(j, "height_cm")?)?,
            weight_kg: u8::from_json(field(j, "weight_kg")?)?,
            attributes: Attributes::from_json(field(j, "attributes")?)?,
            team: Option::<TeamId>::from_json(field(j, "team")?)?,
            condition: u8::from_json(field(j, "condition")?)?,
            form: i8::from_json(field(j, "form")?)?,
        })
    }
}

impl Player {
    pub fn overall(&self) -> u8 {
        self.attributes.weighted_overall(self.position)
    }

    pub fn overall_at(&self, position: Position) -> u8 {
        self.attributes.weighted_overall(position)
    }

    pub fn display_name(&self) -> &str {
        if self.shirt_name.is_empty() {
            &self.name
        } else {
            &self.shirt_name
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamColors {
    pub primary: String,
    pub secondary: String,
    pub goalkeeper: String,
    pub text: String,
}

crate::impl_json_struct!(TeamColors {
    primary,
    secondary,
    goalkeeper,
    text,
});

impl Default for TeamColors {
    fn default() -> Self {
        Self {
            primary: "#FFFFFF".into(),
            secondary: "#000000".into(),
            goalkeeper: "#00AA00".into(),
            text: "#000000".into(),
        }
    }
}

/// Una posición de la formación en coordenadas normalizadas.
/// `x` = 0 arco propio .. 1 arco rival; `y` = 0 banda izquierda .. 1 derecha.
#[derive(Debug, Clone, PartialEq)]
pub struct FormationSlot {
    pub position: Position,
    pub x: f32,
    pub y: f32,
}

crate::impl_json_struct!(FormationSlot { position, x, y });

/// Formación de un equipo.
///
/// `slots` es la alineación base (la de "inicio"). Los otros dos contextos
/// estilo PES ("con pelota" y "sin pelota") viven en [`Formation::contexts`]:
/// mientras no se editen, cada contexto usa `slots`. El JSON conserva el
/// formato histórico `{name, slots}` cuando no hay variantes, y agrega
/// `contexts` sólo si el usuario las editó.
#[derive(Debug, Clone, PartialEq)]
pub struct Formation {
    pub name: String,
    pub slots: Vec<FormationSlot>,
    pub contexts: FormationContexts,
}

impl crate::jsonable::Jsonable for Formation {
    fn to_json(&self) -> crate::jsonable::Json {
        let mut fields: Vec<(String, crate::jsonable::Json)> = vec![
            (
                "name".to_string(),
                crate::jsonable::Jsonable::to_json(&self.name),
            ),
            (
                "slots".to_string(),
                crate::jsonable::Jsonable::to_json(&self.slots),
            ),
        ];
        if !self.contexts.is_empty() {
            fields.push((
                "contexts".to_string(),
                crate::jsonable::Jsonable::to_json(&self.contexts),
            ));
        }
        crate::jsonable::Json::Obj(fields)
    }

    fn from_json(j: &crate::jsonable::Json) -> Result<Self, String> {
        use crate::jsonable::field;
        let name = String::from_json(field(j, "name")?)?;
        let slots = Vec::<FormationSlot>::from_json(field(j, "slots")?)?;
        let contexts = match j.get("contexts") {
            Some(value) => FormationContexts::from_json(value)?,
            None => FormationContexts::default(),
        };
        Ok(Self {
            name,
            slots,
            contexts,
        })
    }
}

impl Formation {
    pub fn from_preset(name: &str, rows: &[(u8, Position)]) -> Self {
        // rows: (cantidad de jugadores, posición), de atrás hacia adelante.
        let mut slots = Vec::new();
        slots.push(FormationSlot {
            position: Position::Gk,
            x: 0.04,
            y: 0.5,
        });
        let line_count = rows.iter().filter(|(n, _)| *n > 0).count() as u8;
        let mut line_index: u8 = 0;
        for (count, position) in rows {
            if *count == 0 {
                continue;
            }
            line_index += 1;
            let x = 0.04 + (line_index as f32 / (line_count as f32 + 1.0)) * 0.88;
            for i in 0..*count {
                let y = (i as f32 + 1.0) / (*count as f32 + 1.0);
                slots.push(FormationSlot {
                    position: *position,
                    x,
                    y,
                });
            }
        }
        Self {
            name: name.to_string(),
            slots,
            contexts: FormationContexts::default(),
        }
    }

    pub fn preset(name: &str) -> Option<Self> {
        let rows: &[&[Position]] = match name {
            "4-3-3" => &[
                &[Position::Lb, Position::Cb, Position::Cb, Position::Rb],
                &[Position::Dmf, Position::Cmf, Position::Amf],
                &[Position::Lwf, Position::Cf, Position::Rwf],
            ],
            "4-4-2" => &[
                &[Position::Lb, Position::Cb, Position::Cb, Position::Rb],
                &[Position::Lmf, Position::Cmf, Position::Cmf, Position::Rmf],
                &[Position::Cf, Position::Cf],
            ],
            "4-2-3-1" => &[
                &[Position::Lb, Position::Cb, Position::Cb, Position::Rb],
                &[Position::Dmf, Position::Dmf],
                &[Position::Lmf, Position::Amf, Position::Rmf],
                &[Position::Cf],
            ],
            "3-5-2" => &[
                &[Position::Cb, Position::Cb, Position::Cb],
                &[
                    Position::Lmf,
                    Position::Dmf,
                    Position::Cmf,
                    Position::Cmf,
                    Position::Rmf,
                ],
                &[Position::Cf, Position::Cf],
            ],
            "5-3-2" => &[
                &[
                    Position::Lb,
                    Position::Cb,
                    Position::Cb,
                    Position::Cb,
                    Position::Rb,
                ],
                &[Position::Cmf, Position::Cmf, Position::Amf],
                &[Position::Cf, Position::Cf],
            ],
            "4-1-4-1" => &[
                &[Position::Lb, Position::Cb, Position::Cb, Position::Rb],
                &[Position::Dmf],
                &[Position::Lmf, Position::Cmf, Position::Cmf, Position::Rmf],
                &[Position::Cf],
            ],
            _ => return None,
        };

        let mut slots = vec![FormationSlot {
            position: Position::Gk,
            x: 0.04,
            y: 0.5,
        }];
        let line_count = rows.len();
        for (line_index, row) in rows.iter().enumerate() {
            let x = 0.04 + ((line_index + 1) as f32 / (line_count as f32 + 1.0)) * 0.88;
            for (i, position) in row.iter().enumerate() {
                slots.push(FormationSlot {
                    position: *position,
                    x,
                    y: (i as f32 + 1.0) / (row.len() as f32 + 1.0),
                });
            }
        }
        Some(Self {
            name: name.to_string(),
            slots,
            contexts: FormationContexts::default(),
        })
    }

    pub fn preset_names() -> &'static [&'static str] {
        &["4-3-3", "4-4-2", "4-2-3-1", "3-5-2", "5-3-2", "4-1-4-1"]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tactics {
    /// 0 = ultra defensivo, 100 = todo al ataque.
    pub attacking: u8,
    pub pressing: u8,
    pub tempo: u8,
    pub width: u8,
    /// Altura de la línea defensiva.
    pub defensive_line: u8,
    pub offside_trap: bool,
    pub formation: Formation,
}

crate::impl_json_struct!(Tactics {
    attacking,
    pressing,
    tempo,
    width,
    defensive_line,
    offside_trap,
    formation,
});

impl Default for Tactics {
    fn default() -> Self {
        Self {
            attacking: 50,
            pressing: 50,
            tempo: 50,
            width: 50,
            defensive_line: 50,
            offside_trap: false,
            formation: Formation::preset("4-3-3").expect("preset válido"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Team {
    pub id: TeamId,
    pub name: String,
    pub short_name: String,
    pub code: String,
    pub country: String,
    pub city: String,
    /// Nombre corto del estadio (histórico, lo muestra la interfaz).
    pub stadium: String,
    /// Modelo completo del estadio: capacidad, instalaciones y economía.
    pub venue: Stadium,
    pub colors: TeamColors,
    /// Kits editados. `None` = se derivan de `colors` al vuelo
    /// ([`Team::kits`]); en JSON el campo es opcional por compatibilidad.
    pub kits: Option<TeamKits>,
    pub tactics: Tactics,
    pub squad: Vec<PlayerId>,
    /// Presupuesto en miles de moneda del juego.
    pub budget: u32,
    pub reputation: u8,
}

impl crate::jsonable::Jsonable for Team {
    fn to_json(&self) -> crate::jsonable::Json {
        let mut fields = vec![
            ("id".into(), self.id.to_json()),
            ("name".into(), self.name.to_json()),
            ("short_name".into(), self.short_name.to_json()),
            ("code".into(), self.code.to_json()),
            ("country".into(), self.country.to_json()),
            ("city".into(), self.city.to_json()),
            ("stadium".into(), self.stadium.to_json()),
            ("colors".into(), self.colors.to_json()),
        ];
        // Campo opcional: sólo se escribe si el equipo tiene kits editados.
        // Sin kits el JSON queda idéntico al de siempre y los guardados viejos
        // siguen siendo válidos en ambos sentidos.
        if let Some(kits) = &self.kits {
            fields.push(("kits".into(), kits.to_json()));
        }
        fields.extend([
            ("tactics".into(), self.tactics.to_json()),
            ("squad".into(), self.squad.to_json()),
            ("budget".into(), self.budget.to_json()),
            ("reputation".into(), self.reputation.to_json()),
            ("venue".into(), self.venue.to_json()),
        ]);
        crate::jsonable::Json::Obj(fields)
    }

    fn from_json(j: &crate::jsonable::Json) -> Result<Self, String> {
        use crate::jsonable::field;
        let stadium = String::from_json(field(j, "stadium")?)?;
        // Compatibilidad con guardados viejos: `venue` es nuevo. Si falta, se
        // arma un estadio por defecto con el nombre que ya tenía el equipo.
        let venue = match j.get("venue") {
            Some(value) => Stadium::from_json(value)?,
            None => Stadium {
                name: stadium.clone(),
                ..Stadium::default()
            },
        };
        Ok(Self {
            id: TeamId::from_json(field(j, "id")?)?,
            name: String::from_json(field(j, "name")?)?,
            short_name: String::from_json(field(j, "short_name")?)?,
            code: String::from_json(field(j, "code")?)?,
            country: String::from_json(field(j, "country")?)?,
            city: String::from_json(field(j, "city")?)?,
            stadium,
            venue,
            colors: TeamColors::from_json(field(j, "colors")?)?,
            // Compatibilidad: un guardado viejo no trae kits y se derivan.
            kits: match j.get("kits") {
                Some(value) => Some(TeamKits::from_json(value)?),
                None => None,
            },
            tactics: Tactics::from_json(field(j, "tactics")?)?,
            squad: Vec::<PlayerId>::from_json(field(j, "squad")?)?,
            budget: u32::from_json(field(j, "budget")?)?,
            reputation: u8::from_json(field(j, "reputation")?)?,
        })
    }
}

impl Team {
    pub fn empty(id: TeamId) -> Self {
        Self {
            id,
            name: format!("Equipo {}", id.0),
            short_name: format!("EQ{}", id.0),
            code: "EQ.".into(),
            country: "Sin país".into(),
            city: String::new(),
            stadium: String::new(),
            venue: Stadium::default(),
            colors: TeamColors::default(),
            kits: None,
            tactics: Tactics::default(),
            squad: Vec::new(),
            budget: 10_000,
            reputation: 50,
        }
    }

    /// Cambia el nombre del estadio en los dos campos que lo guardan: el string
    /// histórico (`stadium`) y el modelo completo (`venue`).
    pub fn set_stadium_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        self.stadium = name.clone();
        self.venue.name = name;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompetitionKind {
    League,
    Cup,
    GroupsAndKnockout,
    SuperCup,
    Friendly,
    /// El usuario define todo el formato.
    Custom,
}

crate::impl_json_enum!(CompetitionKind {
    League,
    Cup,
    GroupsAndKnockout,
    SuperCup,
    Friendly,
    Custom
});

impl CompetitionKind {
    pub fn label(self) -> &'static str {
        match self {
            CompetitionKind::League => "Liga",
            CompetitionKind::Cup => "Copa",
            CompetitionKind::GroupsAndKnockout => "Grupos + Eliminación",
            CompetitionKind::SuperCup => "Supercopa",
            CompetitionKind::Friendly => "Amistoso",
            CompetitionKind::Custom => "Personalizada",
        }
    }
}

// ---------------------------------------------------------------------------
// Reglas de partido
// ---------------------------------------------------------------------------

/// Mínimo de jugadores para armar un plantel o convocar: los once titulares.
pub const MIN_SQUAD_SIZE: u16 = 11;
/// Jugadores mínimos en cancha para que el partido empiece o continúe.
///
/// Ley 3 de IFAB: si un equipo queda con menos de 7 jugadores el partido se
/// abandona (con 11 en cancha, la quinta expulsión lo termina).
pub const MIN_PLAYERS_ON_PITCH: u8 = 7;
/// Tope blando de plantel. No es rígido: subir esta constante lo amplía.
pub const MAX_SQUAD_LIMIT: u16 = 60;
/// Plantel máximo por defecto (el viejo tope de PES era 32).
pub const DEFAULT_MAX_SQUAD: u16 = 40;
/// Ventanas de cambio por defecto: 5 cambios en 3 ventanas.
pub const DEFAULT_SUBSTITUTION_WINDOWS: u8 = 3;
/// Ventanas extra por defecto cuando el partido tiene alargue.
pub const DEFAULT_EXTRA_TIME_SUB_WINDOWS: u8 = 1;

/// Motivo de una sustitución: define si consume ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubstitutionReason {
    /// Cambio táctico.
    Tactical,
    /// Lesión.
    Injury,
    /// Arquero expulsado.
    GoalkeeperSentOff,
}

impl SubstitutionReason {
    pub fn label(self) -> &'static str {
        match self {
            SubstitutionReason::Tactical => "Táctico",
            SubstitutionReason::Injury => "Lesión",
            SubstitutionReason::GoalkeeperSentOff => "Arquero expulsado",
        }
    }

    /// ¿Es un cambio de emergencia (lesión o arquero expulsado)?
    pub fn is_emergency(self) -> bool {
        matches!(
            self,
            SubstitutionReason::Injury | SubstitutionReason::GoalkeeperSentOff
        )
    }
}

/// Reglas de un partido dentro de una competición.
///
/// Los cambios se cuentan dos veces: por cantidad (`substitutions`) y por
/// ventanas (`substitution_windows`), que son las interrupciones en las que se
/// pueden hacer cambios. En el alargue se suma `extra_time_sub_windows` y el
/// entretiempo puede no consumir ventana (`half_time_window`). Los cambios de
/// emergencia por lesión o arquero expulsado tampoco consumen ventana si
/// `emergency_substitutions` está activo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompetitionRules {
    /// Cantidad máxima de sustituciones por partido.
    pub substitutions: u8,
    /// Jugadores en el banco.
    pub bench_size: u8,
    /// Ventanas de cambio: los cambios hechos en la misma interrupción
    /// comparten ventana (lo habitual es 5 cambios en 3 ventanas).
    pub substitution_windows: u8,
    /// Ventanas adicionales cuando el partido tiene alargue.
    pub extra_time_sub_windows: u8,
    /// El entretiempo no consume ventana: los cambios del descanso son gratis.
    pub half_time_window: bool,
    /// Los cambios de emergencia (lesión o arquero expulsado) no consumen
    /// ventana.
    pub emergency_substitutions: bool,
    /// Convocados por partido. `0` = 11 titulares + [`Self::bench_size`].
    pub max_matchday_squad: u16,
    pub extra_time: bool,
    pub penalties: bool,
    pub away_goals: bool,
    /// Minutos de cada partido (90 reales por defecto).
    pub match_minutes: u8,
    pub yellow_card_suspension: bool,
    pub red_card_suspension_matches: u8,
    pub points_win: u8,
    pub points_draw: u8,
    pub points_loss: u8,
    /// Tamaño máximo de plantel, acotado a [`MIN_SQUAD_SIZE`]..=[`MAX_SQUAD_LIMIT`].
    pub max_squad: u16,
}

impl crate::jsonable::Jsonable for CompetitionRules {
    fn to_json(&self) -> crate::jsonable::Json {
        crate::jsonable::Json::Obj(vec![
            ("substitutions".into(), self.substitutions.to_json()),
            ("bench_size".into(), self.bench_size.to_json()),
            (
                "substitution_windows".into(),
                self.substitution_windows.to_json(),
            ),
            (
                "extra_time_sub_windows".into(),
                self.extra_time_sub_windows.to_json(),
            ),
            ("half_time_window".into(), self.half_time_window.to_json()),
            (
                "emergency_substitutions".into(),
                self.emergency_substitutions.to_json(),
            ),
            (
                "max_matchday_squad".into(),
                self.max_matchday_squad.to_json(),
            ),
            ("extra_time".into(), self.extra_time.to_json()),
            ("penalties".into(), self.penalties.to_json()),
            ("away_goals".into(), self.away_goals.to_json()),
            ("match_minutes".into(), self.match_minutes.to_json()),
            (
                "yellow_card_suspension".into(),
                self.yellow_card_suspension.to_json(),
            ),
            (
                "red_card_suspension_matches".into(),
                self.red_card_suspension_matches.to_json(),
            ),
            ("points_win".into(), self.points_win.to_json()),
            ("points_draw".into(), self.points_draw.to_json()),
            ("points_loss".into(), self.points_loss.to_json()),
            ("max_squad".into(), self.max_squad.to_json()),
        ])
    }

    fn from_json(j: &crate::jsonable::Json) -> Result<Self, String> {
        use crate::jsonable::{field, field_or};
        let defaults = Self::default();
        Ok(Self {
            substitutions: u8::from_json(field(j, "substitutions")?)?,
            bench_size: u8::from_json(field(j, "bench_size")?)?,
            // Campos nuevos: un guardado viejo no los tiene y usa el default.
            substitution_windows: field_or(
                j,
                "substitution_windows",
                defaults.substitution_windows,
            )?,
            extra_time_sub_windows: field_or(
                j,
                "extra_time_sub_windows",
                defaults.extra_time_sub_windows,
            )?,
            half_time_window: field_or(j, "half_time_window", defaults.half_time_window)?,
            emergency_substitutions: field_or(
                j,
                "emergency_substitutions",
                defaults.emergency_substitutions,
            )?,
            max_matchday_squad: field_or(j, "max_matchday_squad", defaults.max_matchday_squad)?,
            extra_time: bool::from_json(field(j, "extra_time")?)?,
            penalties: bool::from_json(field(j, "penalties")?)?,
            away_goals: bool::from_json(field(j, "away_goals")?)?,
            match_minutes: u8::from_json(field(j, "match_minutes")?)?,
            yellow_card_suspension: bool::from_json(field(j, "yellow_card_suspension")?)?,
            red_card_suspension_matches: u8::from_json(field(
                j,
                "red_card_suspension_matches",
            )?)?,
            points_win: u8::from_json(field(j, "points_win")?)?,
            points_draw: u8::from_json(field(j, "points_draw")?)?,
            points_loss: u8::from_json(field(j, "points_loss")?)?,
            max_squad: field_or(j, "max_squad", defaults.max_squad)?,
        })
    }
}

impl Default for CompetitionRules {
    fn default() -> Self {
        Self {
            substitutions: 5,
            bench_size: 12,
            substitution_windows: DEFAULT_SUBSTITUTION_WINDOWS,
            extra_time_sub_windows: DEFAULT_EXTRA_TIME_SUB_WINDOWS,
            half_time_window: true,
            emergency_substitutions: true,
            max_matchday_squad: 0,
            extra_time: false,
            penalties: false,
            away_goals: true,
            match_minutes: 90,
            yellow_card_suspension: true,
            red_card_suspension_matches: 1,
            points_win: 3,
            points_draw: 1,
            points_loss: 0,
            max_squad: DEFAULT_MAX_SQUAD,
        }
    }
}

impl CompetitionRules {
    /// Reglas estándar de clubes: 5 cambios en 3 ventanas y banco de 12.
    pub fn standard() -> Self {
        Self::default()
    }

    /// Reglas modernas (5 cambios en 3 ventanas).
    pub fn modern() -> Self {
        Self::default()
    }

    /// Liga: 5 cambios en 3 ventanas, sin alargue ni penales.
    pub fn league() -> Self {
        Self::default()
    }

    /// Amistoso: reglas propias y editables. Sin alargue, penales ni gol de
    /// visitante; 5 cambios en 3 ventanas y banco de 12.
    pub fn friendly() -> Self {
        Self {
            away_goals: false,
            ..Self::default()
        }
    }

    /// Copa: agrega alargue (con su ventana extra) y penales.
    pub fn cup() -> Self {
        Self {
            extra_time: true,
            penalties: true,
            ..Self::default()
        }
    }

    /// Convocados del partido: `max_matchday_squad` o 11 + banco.
    pub fn matchday_squad(&self) -> u16 {
        if self.max_matchday_squad == 0 {
            MIN_SQUAD_SIZE + self.bench_size as u16
        } else {
            self.max_matchday_squad
        }
    }

    /// Suplentes que realmente entran: el banco, acotado por los convocados.
    pub fn effective_bench(&self) -> u8 {
        self.matchday_squad()
            .saturating_sub(MIN_SQUAD_SIZE)
            .min(self.bench_size as u16) as u8
    }

    /// Ventanas totales del partido: las reglamentarias más las del alargue.
    pub fn total_substitution_windows(&self, extra_time: bool) -> u8 {
        let extra = if extra_time {
            self.extra_time_sub_windows
        } else {
            0
        };
        self.substitution_windows.saturating_add(extra)
    }

    /// Ventanas que quedan después de usar `used`.
    pub fn remaining_substitution_windows(&self, used: u8, extra_time: bool) -> u8 {
        self.total_substitution_windows(extra_time)
            .saturating_sub(used)
    }

    /// Cambios que quedan: el máximo menos los ya hechos.
    pub fn remaining_substitutions(&self, used: u8) -> u8 {
        self.substitutions.saturating_sub(used)
    }

    /// ¿Este cambio consume una ventana?
    ///
    /// El cambio táctico siempre consume (salvo en el entretiempo si
    /// [`Self::half_time_window`] está activo); los de emergencia sólo
    /// consumen si [`Self::emergency_substitutions`] está desactivado.
    pub fn consumes_substitution_window(
        &self,
        reason: SubstitutionReason,
        at_half_time: bool,
    ) -> bool {
        if at_half_time && self.half_time_window {
            return false;
        }
        match reason {
            SubstitutionReason::Tactical => true,
            SubstitutionReason::Injury | SubstitutionReason::GoalkeeperSentOff => {
                !self.emergency_substitutions
            }
        }
    }

    /// Ley 3 de IFAB: ¿puede continuar el partido con `players_on_pitch`?
    pub fn can_continue_with(players_on_pitch: u8) -> bool {
        players_on_pitch >= MIN_PLAYERS_ON_PITCH
    }

    /// Plantel máximo acotado al rango permitido.
    pub fn clamped_max_squad(&self) -> u16 {
        self.max_squad.clamp(MIN_SQUAD_SIZE, MAX_SQUAD_LIMIT)
    }

    /// Problemas de coherencia de las reglas (vacío = todo bien).
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if !(1..=11).contains(&self.substitutions) {
            problems.push(format!(
                "{} sustituciones: el rango permitido es 1..=11",
                self.substitutions
            ));
        }
        if !(5..=20).contains(&self.bench_size) {
            problems.push(format!(
                "{} jugadores en el banco: el rango permitido es 5..=20",
                self.bench_size
            ));
        }
        if self.substitutions > self.bench_size {
            problems.push(format!(
                "{} sustituciones con solo {} en el banco",
                self.substitutions, self.bench_size
            ));
        }
        if self.substitutions == 0 {
            if self.substitution_windows != 0 {
                problems.push("sin sustituciones no debería haber ventanas".into());
            }
        } else if self.substitution_windows == 0 {
            problems.push("las sustituciones necesitan al menos una ventana".into());
        } else if self.substitution_windows > self.substitutions {
            problems.push(format!(
                "{} ventanas para {} sustituciones: no puede haber más ventanas que cambios",
                self.substitution_windows, self.substitutions
            ));
        }
        if self.extra_time_sub_windows > 2 {
            problems.push(format!(
                "{} ventanas extra en el alargue: el máximo es 2 (una por mitad)",
                self.extra_time_sub_windows
            ));
        }
        if !(MIN_SQUAD_SIZE..=MAX_SQUAD_LIMIT).contains(&self.max_squad) {
            problems.push(format!(
                "plantel máximo {}: el rango permitido es {}..={}",
                self.max_squad, MIN_SQUAD_SIZE, MAX_SQUAD_LIMIT
            ));
        }
        if self.matchday_squad() < MIN_SQUAD_SIZE {
            problems.push("los convocados no llegan a 11 titulares".into());
        }
        if self.max_matchday_squad > 0 {
            if self.max_matchday_squad > self.max_squad {
                problems.push(format!(
                    "{} convocados para un plantel máximo de {}",
                    self.max_matchday_squad, self.max_squad
                ));
            }
            if self.max_matchday_squad < MIN_SQUAD_SIZE + self.bench_size as u16 {
                problems.push(format!(
                    "{} convocados no alcanzan para 11 titulares + {} en el banco",
                    self.max_matchday_squad, self.bench_size
                ));
            }
        }
        problems
    }
}

/// Formato de competición editable desde el editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompetitionFormat {
    /// 1 = una rueda, 2 = ida y vuelta.
    pub legs: u8,
    pub group_count: u8,
    pub teams_per_group: u8,
    pub qualify_per_group: u8,
    /// 0 = se calcula automáticamente.
    pub knockout_teams: u8,
    pub third_place_match: bool,
    pub neutral_final: bool,
    pub random_draw: bool,
}

crate::impl_json_struct!(CompetitionFormat {
    legs,
    group_count,
    teams_per_group,
    qualify_per_group,
    knockout_teams,
    third_place_match,
    neutral_final,
    random_draw,
});

impl Default for CompetitionFormat {
    fn default() -> Self {
        Self {
            legs: 2,
            group_count: 0,
            teams_per_group: 0,
            qualify_per_group: 0,
            knockout_teams: 0,
            third_place_match: false,
            neutral_final: true,
            random_draw: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Competition {
    pub id: CompetitionId,
    pub name: String,
    pub short_name: String,
    pub kind: CompetitionKind,
    pub country: String,
    pub teams: Vec<TeamId>,
    pub rules: CompetitionRules,
    pub format: CompetitionFormat,
    /// Nivel de división (1 = primera).
    pub level: u8,
    pub reputation: u8,
}

crate::impl_json_struct!(Competition {
    id,
    name,
    short_name,
    kind,
    country,
    teams,
    rules,
    format,
    level,
    reputation,
});

impl Competition {
    pub fn empty(id: CompetitionId) -> Self {
        Self {
            id,
            name: format!("Competición {}", id.0),
            short_name: format!("CMP{}", id.0),
            kind: CompetitionKind::League,
            country: "Sin país".into(),
            teams: Vec::new(),
            rules: CompetitionRules::default(),
            format: CompetitionFormat::default(),
            level: 1,
            reputation: 50,
        }
    }

    pub fn is_league(&self) -> bool {
        matches!(self.kind, CompetitionKind::League)
    }

    pub fn is_knockout(&self) -> bool {
        matches!(
            self.kind,
            CompetitionKind::Cup | CompetitionKind::GroupsAndKnockout
        )
    }

    pub fn has_groups(&self) -> bool {
        matches!(self.kind, CompetitionKind::GroupsAndKnockout)
            || (self.kind == CompetitionKind::Custom && self.format.group_count > 0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Difficulty {
    Beginner,
    Amateur,
    Regular,
    Professional,
    TopPlayer,
    Superstar,
}

crate::impl_json_enum!(Difficulty {
    Beginner,
    Amateur,
    Regular,
    Professional,
    TopPlayer,
    Superstar
});

impl Difficulty {
    pub fn label(self) -> &'static str {
        match self {
            Difficulty::Beginner => "Principiante",
            Difficulty::Amateur => "Amateur",
            Difficulty::Regular => "Normal",
            Difficulty::Professional => "Profesional",
            Difficulty::TopPlayer => "Top Player",
            Difficulty::Superstar => "Superstar",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameSettings {
    pub language: String,
    pub difficulty: Difficulty,
    /// Duración base de una mitad, en minutos, para los partidos que no llevan
    /// reglas propias (el amistoso). Las competiciones y la carrera definen su
    /// duración en [`CompetitionRules::match_minutes`]; la presentación y el
    /// audio no se guardan acá (viven en `display.json` y `audio.cfg`).
    pub half_minutes: u8,
    /// Espejo de `AudioConfig`: el dueño es `audio.cfg` (ver
    /// `rb_app::display::sync_world_settings`).
    pub sound_enabled: bool,
    /// Espejo de `AudioConfig`: el dueño es `audio.cfg`.
    pub music_enabled: bool,
    /// Espejo de `DisplayConfig`: el dueño es `display.json`.
    pub fullscreen: bool,
    /// Espejo de `DisplayConfig`: el dueño es `display.json`.
    pub resolution_width: u32,
    /// Espejo de `DisplayConfig`: el dueño es `display.json`.
    pub resolution_height: u32,
    pub camera_height: f32,
    pub auto_save: bool,
}

crate::impl_json_struct!(GameSettings {
    language,
    difficulty,
    half_minutes,
    sound_enabled,
    music_enabled,
    fullscreen,
    resolution_width,
    resolution_height,
    camera_height,
    auto_save,
});

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            language: "es".into(),
            difficulty: Difficulty::Professional,
            half_minutes: 45,
            sound_enabled: true,
            music_enabled: true,
            fullscreen: false,
            resolution_width: 1280,
            resolution_height: 720,
            camera_height: 20.0,
            auto_save: true,
        }
    }
}

/// Parámetros físicos del partido, editables para tunear el feel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsSettings {
    pub ball_friction: f32,
    pub ball_air_drag: f32,
    pub gravity: f32,
    pub player_acceleration: f32,
    pub player_max_speed: f32,
    pub shoot_power: f32,
    pub pass_power: f32,
    pub tackle_radius: f32,
}

crate::impl_json_struct!(PhysicsSettings {
    ball_friction,
    ball_air_drag,
    gravity,
    player_acceleration,
    player_max_speed,
    shoot_power,
    pass_power,
    tackle_radius,
});

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self {
            ball_friction: 0.42,
            ball_air_drag: 0.18,
            gravity: 9.81,
            player_acceleration: 8.5,
            player_max_speed: 7.6,
            shoot_power: 30.0,
            pass_power: 22.0,
            tackle_radius: 1.1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonable::Jsonable;

    #[test]
    fn position_lines() {
        assert!(Position::Gk.is_goalkeeper());
        assert!(Position::Cb.is_defender());
        assert!(Position::Amf.is_midfielder());
        assert!(Position::Cf.is_forward());
        assert_eq!(Position::Lwf.line(), PositionLine::Attack);
    }

    #[test]
    fn overall_depends_on_position() {
        let attrs = Attributes {
            gk_reflexes: 95,
            gk_handling: 95,
            finishing: 50,
            ..Attributes::default()
        };
        let gk = Player {
            id: PlayerId(1),
            name: "Test".into(),
            shirt_name: "T".into(),
            number: 1,
            position: Position::Gk,
            secondary_positions: vec![],
            age: 25,
            nationality: "AR".into(),
            foot: Foot::Right,
            height_cm: 190,
            weight_kg: 85,
            attributes: attrs,
            team: None,
            condition: 100,
            form: 0,
        };
        let as_gk = gk.overall();
        let as_cf = gk.overall_at(Position::Cf);
        assert!(as_gk > as_cf);
    }

    #[test]
    fn team_json_roundtrip() {
        let team = Team::empty(TeamId(7));
        let json = team.to_json();
        let back = Team::from_json(&json).unwrap();
        assert_eq!(team, back);
    }

    #[test]
    fn team_roundtrip_keeps_the_stadium_model() {
        let mut team = Team::empty(TeamId(9));
        team.set_stadium_name("La Caldera");
        team.venue.capacity = 55_000;
        team.venue.roof = crate::stadium::Roof::Full;
        team.venue.facilities = 8;
        let back = Team::from_json(&team.to_json()).unwrap();
        assert_eq!(team, back);
        assert_eq!(back.venue.name, "La Caldera");
    }

    #[test]
    fn old_team_json_without_venue_still_loads() {
        let mut team = Team::empty(TeamId(3));
        team.set_stadium_name("Viejo Estadio");
        let mut json = team.to_json();
        if let crate::jsonable::Json::Obj(fields) = &mut json {
            fields.retain(|(key, _)| key != "venue");
        }
        let back = Team::from_json(&json).unwrap();
        assert_eq!(back.stadium, "Viejo Estadio");
        assert_eq!(back.venue.name, "Viejo Estadio");
        assert_eq!(
            back.venue,
            Stadium {
                name: "Viejo Estadio".into(),
                ..Stadium::default()
            }
        );
    }

    #[test]
    fn rules_json_roundtrip() {
        let rules = CompetitionRules::modern();
        let back = CompetitionRules::from_json(&rules.to_json()).unwrap();
        assert_eq!(rules, back);
    }

    #[test]
    fn formation_presets_have_eleven() {
        for name in Formation::preset_names() {
            let f = Formation::preset(name).unwrap();
            assert_eq!(f.slots.len(), 11, "formación {name}");
            assert!(f.slots.iter().any(|s| s.position == Position::Gk));
        }
    }

    #[test]
    fn position_codes_roundtrip() {
        for (index, position) in Position::ALL.iter().enumerate() {
            assert_eq!(position.index() as usize, index);
            assert_eq!(Position::from_index(index as u8), *position);
        }
        assert_eq!(Position::from_index(99), Position::Cf);
    }

    fn test_player() -> Player {
        Player {
            id: PlayerId(5),
            name: "Nombre".into(),
            shirt_name: "NOMBRE".into(),
            number: 8,
            position: Position::Cmf,
            secondary_positions: vec![Position::Amf, Position::Dmf],
            age: 27,
            nationality: "AR".into(),
            foot: Foot::Left,
            height_cm: 178,
            weight_kg: 72,
            attributes: Attributes::default(),
            team: Some(TeamId(3)),
            condition: 95,
            form: -1,
        }
    }

    #[test]
    fn player_json_roundtrip_with_secondary_positions() {
        let player = test_player();
        let back = Player::from_json(&player.to_json()).unwrap();
        assert_eq!(player, back);
        assert_eq!(back.secondary_positions, vec![Position::Amf, Position::Dmf]);
    }

    #[test]
    fn old_player_json_without_secondary_positions_loads_as_empty() {
        let mut json = test_player().to_json();
        if let crate::jsonable::Json::Obj(fields) = &mut json {
            fields.retain(|(key, _)| key != "secondary_positions");
        }
        let back = Player::from_json(&json).unwrap();
        assert!(back.secondary_positions.is_empty());
        assert_eq!(back.position, Position::Cmf);
    }

    #[test]
    fn player_json_omits_the_field_when_there_are_no_secondary_positions() {
        let mut player = test_player();
        player.secondary_positions.clear();
        let json = player.to_json();
        assert!(json.get("secondary_positions").is_none());
        assert_eq!(Player::from_json(&json).unwrap(), player);
    }

    #[test]
    fn rules_defaults_cover_windows_and_squad() {
        let rules = CompetitionRules::default();
        assert_eq!(rules.substitutions, 5);
        assert_eq!(rules.bench_size, 12);
        assert_eq!(rules.substitution_windows, 3);
        assert_eq!(rules.extra_time_sub_windows, 1);
        assert!(rules.half_time_window);
        assert!(rules.emergency_substitutions);
        assert_eq!(rules.max_matchday_squad, 0);
        assert_eq!(rules.matchday_squad(), 11 + 12);
        assert_eq!(rules.max_squad, DEFAULT_MAX_SQUAD);
        assert!(rules.validate().is_empty(), "{:?}", rules.validate());
    }

    #[test]
    fn rules_roundtrip_keeps_windows_and_squad() {
        let rules = CompetitionRules {
            substitutions: 5,
            bench_size: 9,
            substitution_windows: 4,
            extra_time_sub_windows: 2,
            half_time_window: false,
            emergency_substitutions: false,
            max_matchday_squad: 20,
            max_squad: 45,
            ..CompetitionRules::league()
        };
        let back = CompetitionRules::from_json(&rules.to_json()).unwrap();
        assert_eq!(rules, back);
    }

    #[test]
    fn old_rules_json_without_new_fields_uses_defaults() {
        let rules = CompetitionRules::standard();
        let mut json = rules.to_json();
        if let crate::jsonable::Json::Obj(fields) = &mut json {
            fields.retain(|(key, _)| {
                !matches!(
                    key.as_str(),
                    "substitution_windows"
                        | "extra_time_sub_windows"
                        | "half_time_window"
                        | "emergency_substitutions"
                        | "max_matchday_squad"
                        | "max_squad"
                )
            });
        }
        let back = CompetitionRules::from_json(&json).unwrap();
        assert_eq!(back, rules);
        assert_eq!(back.substitution_windows, 3);
        assert_eq!(back.max_matchday_squad, 0);
        assert_eq!(back.max_squad, DEFAULT_MAX_SQUAD);
    }

    #[test]
    fn rules_validate_checks_windows_against_substitutions() {
        let mut rules = CompetitionRules {
            substitution_windows: 0,
            ..CompetitionRules::default()
        };
        assert!(!rules.validate().is_empty());

        rules.substitution_windows = 6; // más ventanas que cambios
        assert!(!rules.validate().is_empty());

        rules.substitutions = 6;
        assert!(rules.validate().is_empty(), "{:?}", rules.validate());
    }

    #[test]
    fn matchday_squad_is_starters_plus_bench() {
        let mut rules = CompetitionRules::default();
        assert_eq!(rules.matchday_squad(), 23);
        assert_eq!(rules.effective_bench(), 12);

        rules.max_matchday_squad = 20;
        assert_eq!(rules.matchday_squad(), 20);
        assert_eq!(rules.effective_bench(), 9);

        rules.max_matchday_squad = 0;
        rules.bench_size = 7;
        assert_eq!(rules.matchday_squad(), 18);
    }

    #[test]
    fn extra_time_adds_a_window() {
        let rules = CompetitionRules::default();
        assert_eq!(rules.total_substitution_windows(false), 3);
        assert_eq!(rules.total_substitution_windows(true), 4);
        assert_eq!(rules.remaining_substitution_windows(2, false), 1);
        assert_eq!(rules.remaining_substitution_windows(2, true), 2);
        assert_eq!(rules.remaining_substitution_windows(9, true), 0);
        assert_eq!(rules.remaining_substitutions(3), 2);
        assert_eq!(rules.remaining_substitutions(9), 0);
    }

    #[test]
    fn half_time_and_emergency_substitutions_do_not_consume_windows() {
        let mut rules = CompetitionRules::default();
        assert!(!rules.consumes_substitution_window(SubstitutionReason::Tactical, true));
        assert!(rules.consumes_substitution_window(SubstitutionReason::Tactical, false));
        assert!(!rules.consumes_substitution_window(SubstitutionReason::Injury, false));
        assert!(!rules.consumes_substitution_window(SubstitutionReason::GoalkeeperSentOff, false));

        rules.half_time_window = false;
        rules.emergency_substitutions = false;
        assert!(rules.consumes_substitution_window(SubstitutionReason::Tactical, true));
        assert!(rules.consumes_substitution_window(SubstitutionReason::Injury, false));
        assert!(rules.consumes_substitution_window(SubstitutionReason::GoalkeeperSentOff, false));
        assert!(SubstitutionReason::Injury.is_emergency());
        assert!(!SubstitutionReason::Tactical.is_emergency());
    }

    #[test]
    fn friendly_preset_has_its_own_editable_rules() {
        let mut rules = CompetitionRules::friendly();
        assert_eq!(rules.substitutions, 5);
        assert_eq!(rules.substitution_windows, 3);
        assert_eq!(rules.matchday_squad(), 11 + rules.bench_size as u16);
        assert!(!rules.extra_time && !rules.penalties && !rules.away_goals);
        assert!(rules.validate().is_empty(), "{:?}", rules.validate());

        // El amistoso se edita como cualquier otra competición.
        rules.substitutions = 7;
        rules.substitution_windows = 4;
        rules.bench_size = 9;
        rules.extra_time = true;
        assert!(rules.validate().is_empty(), "{:?}", rules.validate());
        assert_eq!(rules.matchday_squad(), 20);
        assert_eq!(rules.total_substitution_windows(true), 5);
    }

    #[test]
    fn max_squad_is_not_rigid_at_32() {
        let mut rules = CompetitionRules::default();
        assert!(rules.max_squad > 32);

        rules.max_squad = 60;
        assert_eq!(rules.clamped_max_squad(), 60);
        rules.max_squad = 500;
        assert_eq!(rules.clamped_max_squad(), MAX_SQUAD_LIMIT);
        rules.max_squad = 0;
        assert_eq!(rules.clamped_max_squad(), MIN_SQUAD_SIZE);
    }

    #[test]
    fn minimum_players_on_pitch_follows_law_3() {
        assert_eq!(MIN_PLAYERS_ON_PITCH, 7);
        assert!(!CompetitionRules::can_continue_with(6));
        assert!(CompetitionRules::can_continue_with(7));
        assert!(CompetitionRules::can_continue_with(11));
    }
}
