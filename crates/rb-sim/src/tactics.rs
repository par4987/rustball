//! Tácticas e instrucciones de equipo inspiradas en el Game Plan de PES 2017.
//!
//! El Game Plan de PES separa el comportamiento del equipo en dos capas: las
//! *instrucciones* (cuánto presionar, dónde parar la línea, cómo marcar) y el
//! *estilo* de juego (posesión o contragolpe). Rustball guarda ambas cosas en
//! [`TeamInstructions`] y ofrece atajos por equipo en [`TacticalPreset`].
//!
//! # Instrucciones ([`TeamInstructions`])
//!
//! | Campo | Rango | Efecto en la simulación |
//! |---|---|---|
//! | [`pressing`](TeamInstructions::pressing) | baja / media / alta | Altura del bloque sin balón, cuántos metros persigue el que presiona, frecuencia e intensidad de quites y barridas. |
//! | [`defensive_line`](TeamInstructions::defensive_line) | 0..100 | Altura de la línea defensiva: 0 repliega casi al área, 100 juega casi en mitad de cancha. Con la presión alta la línea acompaña. |
//! | [`width`](TeamInstructions::width) | 0..100 | Amplitud de la formación: 0 junta el bloque por el centro, 100 lo estira hasta las bandas. |
//! | [`tempo`](TeamInstructions::tempo) | 0..100 | Ritmo ofensivo: probabilidad de soltar el pase (y de conservar la ventaja arbitral). |
//! | [`style`](TeamInstructions::style) | equilibrado / posesión / contragolpe | Con posesión se juega corto y se acompaña el balón; con contragolpe se busca el pase directo en la ventana posterior a la recuperación. |
//! | [`marking`](TeamInstructions::marking) | zonal / al hombre | Zonal: cada defensor cuida su zona entre el balón y el arco. Al hombre: sale a pegarse al rival más cercano. |
//! | [`offside_trap`](TeamInstructions::offside_trap) | sí / no | La línea sube para dejar al rival en offside. Riesgo: si el rival rompe la línea queda mano a mano. |
//! | [`tackle_aggression`](TeamInstructions::tackle_aggression) | 0..100 | Agresividad de las entradas: más intentos de quite y de barrida (y más faltas posibles). |
//! | [`attack_support`](TeamInstructions::attack_support) | 1..3 | Cuántos jugadores acompañan cada ataque: 1 conservador, 2 equilibrado, 3 agresivo. También fija cuántos atacantes poblan el área en córners y tiros libres ofensivos. |
//! | [`fluidity`](TeamInstructions::fluidity) | 0..100 | 0 = formación rígida: cada uno mantiene su puesto. 100 = formación fluida: los jugadores intercambian zonas y cubren los huecos que deja el que sube. |
//!
//! La `MatchTeam::tactics` de [`rb_data`] sigue mandando sobre presión,
//! línea, amplitud, ritmo y trampa: el panel de tácticas del juego puede
//! editarlas en vivo y el motor las superpone a las instrucciones base. El
//! estilo, el marcaje, la agresividad de entradas, el apoyo al ataque y la
//! fluidez son específicos de estas instrucciones.
//!
//! `rb_data::Tactics` todavía no tiene campos para las instrucciones
//! avanzadas. Para no inventar una proyección que corrompa el panel clásico,
//! [`TeamInstructions::encode`] y [`TeamInstructions::decode`] ofrecen un
//! formato de texto estable para que la app las guarde donde pueda, y las
//! asignaciones por jugador se serializan con
//! [`TeamOrders::encode`] / [`TeamOrders::decode`].
//!
//! # Instrucciones por jugador ([`TeamOrders`])
//!
//! | Dato | Valores | Efecto |
//! |---|---|---|
//! | [`PlayerDuty`] | por defecto / quedarse atrás / subir siempre / marcar al hombre | Cambia el puesto base del jugador, si se suma al ataque y a quién sigue cuando el rival tiene el balón. |
//! | `corner_role` | ejecutor, primer palo, segundo palo, punto penal, frontal, rebote, pase corto, quedarse | Función en un córner. Sin asignación manual, el motor elige a los mejores cabeceadores. |
//! | `free_kick_role` | los mismos roles | Función en un tiro libre ofensivo. |
//!
//! # Presets ([`TacticalPreset`])
//!
//! | Preset | Presión | Línea | Amplitud | Ritmo | Estilo | Marcaje | Trampa | Entradas |
//! |---|---|---|---|---|---|---|---|---|
//! | `Balanced` | media | 50 | 50 | 50 | equilibrado | zonal | no | 50 |
//! | `TikiTaka` | alta | 65 | 62 | 40 | posesión | zonal | no | 40 |
//! | `CounterAttack` | baja | 38 | 45 | 78 | contragolpe | zonal | no | 55 |
//! | `HighPress` | alta | 82 | 52 | 65 | posesión | zonal | sí | 85 |
//! | `Catenaccio` | baja | 18 | 38 | 32 | contragolpe | zonal | no | 65 |
//!
//! Los presets se aplican desde [`MatchConfig`](crate::MatchConfig) con
//! `MatchConfig::with_presets`, desde un [`MatchPlan`] armado a mano, o en vivo
//! con `MatchEngine::set_team_preset`.
//!
//! # Ejemplo
//!
//! ```
//! use rb_sim::{MatchConfig, MatchEngine, MatchPlan, TacticalPreset};
//! # use rb_data::World;
//! let world = World::sample();
//! let home = *world.teams.keys().next().unwrap();
//! let away = *world.teams.keys().nth(1).unwrap();
//! let config = MatchConfig::friendly(&world, home, away, 7);
//! let setup = config.with_presets(TacticalPreset::TikiTaka, TacticalPreset::Catenaccio);
//! let engine = MatchEngine::from_setup(&world, setup);
//! assert_eq!(engine.instructions(0).style, rb_sim::PlayingStyle::Possession);
//! ```

use rb_data::{PlayerId, Tactics};

/// Intensidad con la que el equipo presiona sin balón.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PressingLevel {
    /// Bloque bajo: espera y defiende cerca de su área.
    Low,
    /// Presión de media cancha.
    #[default]
    Medium,
    /// Presión arriba, sobre la salida del rival.
    High,
}

impl PressingLevel {
    pub const ALL: [PressingLevel; 3] = [PressingLevel::Low, PressingLevel::Medium, PressingLevel::High];

    /// Convierte un valor 0..100 (el de `rb_data::Tactics`) en nivel.
    pub fn from_u8(value: u8) -> Self {
        match value {
            0..=33 => PressingLevel::Low,
            34..=66 => PressingLevel::Medium,
            _ => PressingLevel::High,
        }
    }

    /// Valor 0..100 equivalente, para escribirlo de vuelta en `Tactics`.
    pub fn value(self) -> u8 {
        match self {
            PressingLevel::Low => 20,
            PressingLevel::Medium => 50,
            PressingLevel::High => 85,
        }
    }

    /// Multiplicador de intensidad de presión (1.0 = media).
    pub fn factor(self) -> f32 {
        match self {
            PressingLevel::Low => 0.65,
            PressingLevel::Medium => 1.0,
            PressingLevel::High => 1.45,
        }
    }

    /// Etiqueta corta en español.
    pub fn label(self) -> &'static str {
        match self {
            PressingLevel::Low => "baja",
            PressingLevel::Medium => "media",
            PressingLevel::High => "alta",
        }
    }
}

/// Esquema de marcaje del equipo sin balón.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkingScheme {
    /// Cada jugador cuida su zona.
    #[default]
    Zonal,
    /// Cada defensor se pega al rival más cercano.
    Man,
}

impl MarkingScheme {
    /// Etiqueta corta en español.
    pub fn label(self) -> &'static str {
        match self {
            MarkingScheme::Zonal => "zonal",
            MarkingScheme::Man => "al hombre",
        }
    }
}

/// Estilo ofensivo del equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayingStyle {
    /// Sin sesgo: elige según la situación.
    #[default]
    Balanced,
    /// Posesión: pases cortos, apoyo cerca del balón y bloque que acompaña.
    Possession,
    /// Contragolpe: tras recuperar se busca el pase directo y el desmarque.
    Counter,
}

impl PlayingStyle {
    /// Etiqueta corta en español.
    pub fn label(self) -> &'static str {
        match self {
            PlayingStyle::Balanced => "equilibrado",
            PlayingStyle::Possession => "posesión",
            PlayingStyle::Counter => "contragolpe",
        }
    }
}

/// Instrucciones completas de un equipo: son la traducción jugable del Game
/// Plan de PES al motor de Rustball.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TeamInstructions {
    /// Presión sin balón.
    pub pressing: PressingLevel,
    /// Altura de la línea defensiva (0..100).
    pub defensive_line: u8,
    /// Amplitud de la formación (0..100).
    pub width: u8,
    /// Ritmo ofensivo (0..100).
    pub tempo: u8,
    /// Estilo con balón.
    pub style: PlayingStyle,
    /// Esquema de marcaje.
    pub marking: MarkingScheme,
    /// Trampa del offside.
    pub offside_trap: bool,
    /// Agresividad de las entradas (0..100).
    pub tackle_aggression: u8,
    /// Nivel de "sumarse al ataque" (1..3): cuántos jugadores acompañan cada
    /// ataque y cuántos pueblan el área a balón parado ofensivo.
    pub attack_support: u8,
    /// Fluidez de la formación (0..100): 0 rígida, 100 fluida.
    pub fluidity: u8,
}

impl Default for TeamInstructions {
    fn default() -> Self {
        Self::from_tactics(&Tactics::default())
    }
}

impl TeamInstructions {
    /// Deriva las instrucciones de las tácticas guardadas en `rb_data`.
    ///
    /// El estilo se deduce de la actitud: un equipo muy ofensivo tiende a la
    /// posesión; uno defensivo o de ritmo alto, al contragolpe. El marcaje
    /// arranca en zonal y la agresividad de entradas mezcla presión y ataque.
    pub fn from_tactics(tactics: &Tactics) -> Self {
        let style = if tactics.attacking >= 60 {
            PlayingStyle::Possession
        } else if tactics.attacking <= 40 || tactics.tempo >= 72 {
            PlayingStyle::Counter
        } else {
            PlayingStyle::Balanced
        };
        Self {
            pressing: PressingLevel::from_u8(tactics.pressing),
            defensive_line: tactics.defensive_line,
            width: tactics.width,
            tempo: tactics.tempo,
            style,
            marking: MarkingScheme::Zonal,
            offside_trap: tactics.offside_trap,
            tackle_aggression: ((tactics.pressing as u16 + tactics.attacking as u16) / 2) as u8,
            attack_support: attack_support_from_attacking(tactics.attacking),
            // `Tactics` no sabe de fluidez: por defecto se juega rígido y la
            // app lo cambia con la API avanzada.
            fluidity: 0,
        }
    }

    /// Escribe en `Tactics` los campos que ese formato entiende (todo menos
    /// estilo, marcaje y agresividad de entradas). Así el panel de tácticas y
    /// el resto del juego siguen viendo valores coherentes.
    pub fn apply_to_tactics(self, tactics: &mut Tactics) {
        tactics.pressing = self.pressing.value();
        tactics.defensive_line = self.defensive_line;
        tactics.width = self.width;
        tactics.tempo = self.tempo;
        tactics.offside_trap = self.offside_trap;
    }

    /// Agresividad de entrada normalizada (0..1).
    pub fn aggression_factor(self) -> f32 {
        self.tackle_aggression as f32 / 100.0
    }

    /// Nivel de apoyo al ataque acotado a 1..3.
    pub fn support_level(self) -> u8 {
        self.attack_support.clamp(ATTACK_SUPPORT_MIN, ATTACK_SUPPORT_MAX)
    }

    /// Cuántos jugadores de campo acompañan cada ataque (sin contar al que
    /// lleva el balón).
    pub fn support_joiners(self) -> usize {
        support_joiners(self.support_level())
    }

    /// Cuántos atacantes pueblan el área en un córner.
    pub fn corner_runners(self) -> usize {
        corner_box_runners(self.support_level())
    }

    /// Fluidez normalizada (0..1).
    pub fn fluidity_factor(self) -> f32 {
        self.fluidity.min(100) as f32 / 100.0
    }

    /// Resumen legible para reportes y documentación.
    pub fn summary(self) -> String {
        format!(
            "presión {}, línea {}, amplitud {}, ritmo {}, estilo {}, marcaje {}, trampa {}, entradas {}, apoyo {}, fluidez {}",
            self.pressing.label(),
            self.defensive_line,
            self.width,
            self.tempo,
            self.style.label(),
            self.marking.label(),
            if self.offside_trap { "sí" } else { "no" },
            self.tackle_aggression,
            self.support_level(),
            self.fluidity,
        )
    }

    /// Serializa las instrucciones a un formato de texto estable (para
    /// guardarlas junto al equipo, ya que `rb_data::Tactics` no tiene los
    /// campos avanzados).
    pub fn encode(self) -> String {
        let style = match self.style {
            PlayingStyle::Balanced => 0,
            PlayingStyle::Possession => 1,
            PlayingStyle::Counter => 2,
        };
        let marking = match self.marking {
            MarkingScheme::Zonal => 0,
            MarkingScheme::Man => 1,
        };
        format!(
            "v1,{},{},{},{},{},{},{},{},{},{}",
            self.pressing.value(),
            self.defensive_line.min(100),
            self.width.min(100),
            self.tempo.min(100),
            style,
            marking,
            u8::from(self.offside_trap),
            self.tackle_aggression.min(100),
            self.support_level(),
            self.fluidity.min(100),
        )
    }

    /// Lee el formato de [`TeamInstructions::encode`].
    pub fn decode(text: &str) -> Option<Self> {
        let mut parts = text.trim().split(',');
        if parts.next()? != "v1" {
            return None;
        }
        let pressing = PressingLevel::from_u8(parse_u8(parts.next()?)?);
        let defensive_line = parse_u8(parts.next()?)?.min(100);
        let width = parse_u8(parts.next()?)?.min(100);
        let tempo = parse_u8(parts.next()?)?.min(100);
        let style = match parse_u8(parts.next()?)? {
            0 => PlayingStyle::Balanced,
            1 => PlayingStyle::Possession,
            2 => PlayingStyle::Counter,
            _ => return None,
        };
        let marking = match parse_u8(parts.next()?)? {
            0 => MarkingScheme::Zonal,
            1 => MarkingScheme::Man,
            _ => return None,
        };
        let offside_trap = parse_u8(parts.next()?)? != 0;
        let tackle_aggression = parse_u8(parts.next()?)?.min(100);
        let attack_support =
            parse_u8(parts.next()?)?.clamp(ATTACK_SUPPORT_MIN, ATTACK_SUPPORT_MAX);
        let fluidity = parse_u8(parts.next()?)?.min(100);
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            pressing,
            defensive_line,
            width,
            tempo,
            style,
            marking,
            offside_trap,
            tackle_aggression,
            attack_support,
            fluidity,
        })
    }
}

impl From<&Tactics> for TeamInstructions {
    fn from(tactics: &Tactics) -> Self {
        TeamInstructions::from_tactics(tactics)
    }
}

/// Preset de estilo: atajos al Game Plan típico de cada escuela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TacticalPreset {
    /// Equilibrado, el punto de partida.
    #[default]
    Balanced,
    /// Tiki-taka: posesión, presión alta y bloque junto.
    TikiTaka,
    /// Contraataque: bloque medio-bajo y salida directa.
    CounterAttack,
    /// Presión alta: asfixiar la salida y jugar con la línea adelantada.
    HighPress,
    /// Catenaccio: replegarse y cerrar el área.
    Catenaccio,
}

impl TacticalPreset {
    pub const ALL: [TacticalPreset; 5] = [
        TacticalPreset::Balanced,
        TacticalPreset::TikiTaka,
        TacticalPreset::CounterAttack,
        TacticalPreset::HighPress,
        TacticalPreset::Catenaccio,
    ];

    /// Nombre en minúsculas con guiones (identificador estable).
    pub fn name(self) -> &'static str {
        match self {
            TacticalPreset::Balanced => "balanced",
            TacticalPreset::TikiTaka => "tiki-taka",
            TacticalPreset::CounterAttack => "counter-attack",
            TacticalPreset::HighPress => "high-press",
            TacticalPreset::Catenaccio => "catenaccio",
        }
    }

    /// Etiqueta en español para mostrar en el juego.
    pub fn label(self) -> &'static str {
        match self {
            TacticalPreset::Balanced => "Equilibrado",
            TacticalPreset::TikiTaka => "Tiki-taka",
            TacticalPreset::CounterAttack => "Contraataque",
            TacticalPreset::HighPress => "Presión alta",
            TacticalPreset::Catenaccio => "Catenaccio",
        }
    }

    /// Interpreta un nombre escrito a mano (`"tiki-taka"`, `"presión alta"`,
    /// `"contraataque"`, ...). Ignora mayúsculas, acentos y separadores.
    pub fn from_name(name: &str) -> Option<Self> {
        let normalized: String = name
            .to_lowercase()
            .replace(['á', 'à', 'ä'], "a")
            .replace(['é', 'è', 'ë'], "e")
            .replace(['í', 'ì', 'ï'], "i")
            .replace(['ó', 'ò', 'ö'], "o")
            .replace(['ú', 'ù', 'ü'], "u")
            .chars()
            .map(|c| if c == ' ' || c == '_' { '-' } else { c })
            .collect();
        match normalized.trim_matches('-') {
            "balanced" | "equilibrado" | "default" => Some(TacticalPreset::Balanced),
            "tiki-taka" | "tikitaka" | "posesion" => Some(TacticalPreset::TikiTaka),
            "counter-attack" | "counter" | "contraataque" | "contra" => {
                Some(TacticalPreset::CounterAttack)
            }
            "high-press" | "presion-alta" | "presing-alto" => Some(TacticalPreset::HighPress),
            "catenaccio" | "defensivo" => Some(TacticalPreset::Catenaccio),
            _ => None,
        }
    }

    /// Instrucciones del preset.
    pub fn instructions(self) -> TeamInstructions {
        match self {
            TacticalPreset::Balanced => TeamInstructions {
                pressing: PressingLevel::Medium,
                defensive_line: 50,
                width: 50,
                tempo: 50,
                style: PlayingStyle::Balanced,
                marking: MarkingScheme::Zonal,
                offside_trap: false,
                tackle_aggression: 50,
                attack_support: 2,
                fluidity: 0,
            },
            TacticalPreset::TikiTaka => TeamInstructions {
                pressing: PressingLevel::High,
                defensive_line: 65,
                width: 62,
                tempo: 40,
                style: PlayingStyle::Possession,
                marking: MarkingScheme::Zonal,
                offside_trap: false,
                tackle_aggression: 40,
                attack_support: 2,
                fluidity: 80,
            },
            TacticalPreset::CounterAttack => TeamInstructions {
                pressing: PressingLevel::Low,
                defensive_line: 38,
                width: 45,
                tempo: 78,
                style: PlayingStyle::Counter,
                marking: MarkingScheme::Zonal,
                offside_trap: false,
                tackle_aggression: 55,
                attack_support: 1,
                fluidity: 30,
            },
            TacticalPreset::HighPress => TeamInstructions {
                pressing: PressingLevel::High,
                defensive_line: 82,
                width: 52,
                tempo: 65,
                style: PlayingStyle::Possession,
                marking: MarkingScheme::Zonal,
                offside_trap: true,
                tackle_aggression: 85,
                attack_support: 3,
                fluidity: 65,
            },
            TacticalPreset::Catenaccio => TeamInstructions {
                pressing: PressingLevel::Low,
                defensive_line: 18,
                width: 38,
                tempo: 32,
                style: PlayingStyle::Counter,
                marking: MarkingScheme::Zonal,
                offside_trap: false,
                tackle_aggression: 65,
                attack_support: 1,
                fluidity: 20,
            },
        }
    }
}

/// Plan táctico de un partido: las instrucciones de cada equipo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchPlan {
    pub home: TeamInstructions,
    pub away: TeamInstructions,
}

impl Default for MatchPlan {
    fn default() -> Self {
        Self::from_presets(TacticalPreset::Balanced, TacticalPreset::Balanced)
    }
}

impl MatchPlan {
    pub fn new(home: TeamInstructions, away: TeamInstructions) -> Self {
        Self { home, away }
    }

    /// Plan con instrucciones ya armadas para cada equipo.
    pub fn from_instructions(home: TeamInstructions, away: TeamInstructions) -> Self {
        Self { home, away }
    }

    /// Plan a partir de un preset por equipo.
    pub fn from_presets(home: TacticalPreset, away: TacticalPreset) -> Self {
        Self {
            home: home.instructions(),
            away: away.instructions(),
        }
    }

    /// Instrucciones del equipo 0 (local) o 1 (visitante).
    pub fn team(&self, team: usize) -> TeamInstructions {
        if team == 0 {
            self.home
        } else {
            self.away
        }
    }
}

// ---------------------------------------------------------------------------
// Instrucciones avanzadas: apoyo al ataque, fluidez, balón parado y órdenes
// por jugador.
// ---------------------------------------------------------------------------

/// Mínimo del nivel de apoyo al ataque.
pub const ATTACK_SUPPORT_MIN: u8 = 1;
/// Máximo del nivel de apoyo al ataque.
pub const ATTACK_SUPPORT_MAX: u8 = 3;

/// Deriva el nivel de apoyo al ataque de la actitud clásica (0..100).
pub fn attack_support_from_attacking(attacking: u8) -> u8 {
    match attacking {
        0..=40 => 1,
        41..=60 => 2,
        _ => 3,
    }
}

/// Cuántos jugadores de campo acompañan cada ataque según el nivel: 2, 4 o 6
/// (sin contar al que lleva el balón ni al arquero).
pub fn support_joiners(level: u8) -> usize {
    match level.clamp(ATTACK_SUPPORT_MIN, ATTACK_SUPPORT_MAX) {
        1 => 2,
        2 => 4,
        _ => 6,
    }
}

/// Cuántos atacantes pueblan el área en un córner según el nivel: 3, 5 o 6.
pub fn corner_box_runners(level: u8) -> usize {
    match level.clamp(ATTACK_SUPPORT_MIN, ATTACK_SUPPORT_MAX) {
        1 => 3,
        2 => 5,
        _ => 6,
    }
}

/// Puntaje de juego aéreo de un jugador (0..): altura, físico y definición.
/// Es el criterio con el que se eligen los que suben al área si no hay
/// selección manual.
pub fn header_rating(height_cm: u16, physical: u8, finishing: u8) -> f32 {
    height_cm as f32 * 0.45 + physical as f32 * 0.40 + finishing as f32 * 0.15
}

/// Alcance vertical (m) de un jugador en un duelo aéreo: estatura más el salto
/// que le dan el físico (impulso) y la explosividad (arranque del salto).
pub fn aerial_reach(height_cm: u16, physical: u8, acceleration: u8) -> f32 {
    let height = height_cm as f32 / 100.0;
    let jump = 0.30 + physical as f32 / 99.0 * 0.28 + acceleration as f32 / 99.0 * 0.12;
    height * 0.94 + jump
}

/// Habilidad aérea (0..100) de un jugador: salto (estatura, físico y
/// explosividad), fuerza y técnica de cabeceo (definición y control del balón).
///
/// Es el número que se compara en un duelo aéreo y el que decide la calidad del
/// cabezazo: no alcanza con ser alto, hay que ganar el salto y dirigirlo.
pub fn aerial_skill(
    height_cm: u16,
    physical: u8,
    acceleration: u8,
    finishing: u8,
    ball_control: u8,
) -> f32 {
    let height = ((height_cm as f32 - 150.0) / 60.0).clamp(0.0, 1.0);
    (height * 22.0
        + physical as f32 * 0.30
        + acceleration as f32 * 0.12
        + finishing as f32 * 0.18
        + ball_control as f32 * 0.18)
        .clamp(0.0, 100.0)
}

/// Probabilidad de que el jugador con habilidad aérea `mine` gane el duelo
/// contra uno con `rival` que está a `rival_distance` metros del punto de
/// caída.
///
/// La habilidad decide entre iguales y la cercanía pesa: el que llega antes al
/// balón tiene ventaja aunque sea un poco peor en el aire. Nunca es una
/// certeza: en un duelo aéreo el que salta antes puede perder igual.
pub fn aerial_duel_share(mine: f32, rival: f32, rival_distance: f32) -> f32 {
    let skill = (mine.max(0.0) + 20.0) / (mine.max(0.0) + rival.max(0.0) + 40.0);
    let proximity = (1.0 - rival_distance.clamp(0.0, 2.5) / 2.5).clamp(0.0, 1.0);
    (skill * (1.0 - proximity * 0.30) + proximity * 0.10).clamp(0.08, 0.92)
}

// ---------------------------------------------------------------------------
// AER-01 · Duelo aéreo como contienda paramétrica
// ---------------------------------------------------------------------------

/// Parámetros del modelo de duelo aéreo de PES (`pairAnime.json`), traducidos a
/// metros y probabilidades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AerialDuelParams {
    /// Diferencia de parámetro máxima que se considera.
    pub param_diff_max: f32,
    /// Tasa de la diferencia de parámetro con un balón alto.
    pub rate_high_ball: f32,
    /// Tasa con un balón normal.
    pub rate_ball: f32,
    /// Tasa del ajuste por posición relative al punto de caída.
    pub rate_position: f32,
    /// Diferencia a partir de la cual hay primer contacto: el mejor llega
    /// antes y no hay contienda.
    pub first_contact_margin: f32,
    /// Alcance horizontal (m) con el que se mide la ventaja de posición.
    pub reach: f32,
}

impl Default for AerialDuelParams {
    fn default() -> Self {
        Self {
            param_diff_max: 20.0,
            rate_high_ball: 0.125,
            rate_ball: 0.25,
            rate_position: 0.2,
            first_contact_margin: 10.0,
            reach: 3.0,
        }
    }
}

/// Un jugador en la contienda por un balón aéreo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AerialCandidate {
    /// Poderío aéreo (0..100): salto, físico y técnica de cabeza.
    pub skill: f32,
    /// Distancia horizontal al punto de caída (m).
    pub distance: f32,
    /// Tiempo estimado de llegada al punto de caída (s).
    pub arrival: f32,
}

impl AerialCandidate {
    pub fn new(skill: f32, distance: f32, arrival: f32) -> Self {
        Self {
            skill,
            distance,
            arrival,
        }
    }
}

/// Resultado de la contienda aérea: diferencia de parámetro acotada, ventaja
/// de posición y probabilidad de que gane el primero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AerialDuel {
    /// Diferencia de parámetro acotada a ±`param_diff_max` (positiva = gana el primero).
    pub param_diff: f32,
    /// Ventaja de posición normalizada (-1..1) del primero.
    pub position_edge: f32,
    /// Probabilidad de que gane el primero.
    pub first_win: f32,
    /// El primero llega antes por el margen de primer contacto: sin azar.
    pub first_contact: bool,
}

impl AerialDuel {
    /// Resuelve la contienda con los parámetros por defecto.
    pub fn resolve(first: AerialCandidate, second: AerialCandidate, ball_height: f32) -> Self {
        Self::resolve_with(first, second, ball_height, &AerialDuelParams::default())
    }

    /// Resuelve la contienda: cada jugador vale por su habilidad aérea y por
    /// su posición relative al punto de caída (distancia y tiempo de llegada).
    ///
    /// La diferencia de habilidad se acota a ±20 y pesa más en un balón normal
    /// que en uno alto (en el alto la posición manda más). Si la diferencia
    /// supera el margen de primer contacto, el mejor llega antes y gana sin
    /// sorteo.
    pub fn resolve_with(
        first: AerialCandidate,
        second: AerialCandidate,
        ball_height: f32,
        params: &AerialDuelParams,
    ) -> Self {
        let raw_diff = first.skill - second.skill;
        let param_diff = raw_diff.clamp(-params.param_diff_max, params.param_diff_max);
        // Posición: estar más cerca y llegar antes suma; se normaliza a -1..1.
        let distance_edge =
            ((second.distance - first.distance) / params.reach.max(0.1)).clamp(-1.0, 1.0);
        let arrival_edge = ((second.arrival - first.arrival) / 0.5).clamp(-1.0, 1.0);
        let position_edge = (distance_edge * 0.6 + arrival_edge * 0.4).clamp(-1.0, 1.0);
        let rate = if ball_height > 1.8 {
            params.rate_high_ball
        } else {
            params.rate_ball
        };
        // La diferencia se normaliza a su máximo para que la tasa de PES sea
        // una fracción de probabilidad: con `diff` al tope, el balón normal
        // pesa el doble que el alto (en el alto la posición manda más).
        let edge = param_diff / params.param_diff_max.max(0.1);
        let first_win =
            (0.5 + edge * rate * 2.0 + position_edge * params.rate_position).clamp(0.02, 0.98);
        Self {
            param_diff,
            position_edge,
            first_win,
            first_contact: raw_diff.abs() > params.first_contact_margin,
        }
    }

    /// Índice del ganador (0 = primero, 1 = segundo) dado un sorteo en 0..1.
    pub fn winner(&self, roll: f32) -> usize {
        if self.first_contact {
            if self.param_diff >= 0.0 {
                0
            } else {
                1
            }
        } else if roll < self.first_win {
            0
        } else {
            1
        }
    }
}

/// Qué hace un jugador cuando le llega un balón aéreo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AerialAction {
    /// Cabezazo ofensivo: se ataca el arco.
    AttackingHeader,
    /// Cabezazo defensivo: se despeja lejos del arco propio.
    DefensiveHeader,
    /// Pase con la cabeza: balón amortiguado a un compañero.
    PassHeader,
    /// Control orientado: el pecho amortigua y baja el balón al piso.
    ChestControl,
}

/// Distancia máxima al arco rival (m) en la que un cabezazo busca el arco:
/// más lejos no es un remate con sentido.
pub const HEADER_SHOT_RANGE: f32 = 28.0;
/// Distancia máxima (m) al compañero para intentar un pase con la cabeza.
pub const HEADER_PASS_RANGE: f32 = 22.0;
/// Altura máxima (m) del balón para bajarlo con el pecho.
pub const CHEST_MAX_HEIGHT: f32 = 1.7;

/// Decide la acción aérea según dónde está la jugada, la presión rival, la
/// altura del balón y la técnica del jugador.
///
/// Orden de prioridad (cascada de selector):
/// 1. dentro del área propia se despeja, sin adornos;
/// 2. en campo rival y cerca del arco se cabecea al arco (remate);
/// 3. un balón a media altura, con espacio y técnica suficiente se baja con el
///    pecho (control orientado) en vez de cabecearlo sin destino;
/// 4. si hay un compañero a distancia de pase, se la juega con la cabeza
///    (también al arquero);
/// 5. en el resto de la cancha se despeja (nunca se "remata" desde lejos).
#[allow(clippy::too_many_arguments)]
pub fn aerial_action(
    attacking_half: bool,
    own_box: bool,
    rival_distance: f32,
    height: f32,
    skill: f32,
    goal_distance: f32,
    mate_distance: f32,
) -> AerialAction {
    if own_box {
        return AerialAction::DefensiveHeader;
    }
    if attacking_half && goal_distance <= HEADER_SHOT_RANGE {
        return AerialAction::AttackingHeader;
    }
    if height <= CHEST_MAX_HEIGHT && rival_distance >= 2.0 && skill >= 40.0 {
        return AerialAction::ChestControl;
    }
    if mate_distance <= HEADER_PASS_RANGE {
        return AerialAction::PassHeader;
    }
    AerialAction::DefensiveHeader
}

fn parse_u8(text: &str) -> Option<u8> {
    text.trim().parse().ok()
}

/// Rol de un jugador en un córner o tiro libre ofensivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum SetPieceRole {
    /// Ejecuta el centro.
    Taker,
    /// Ataca el primer palo.
    NearPost,
    /// Ataca el segundo palo.
    #[default]
    FarPost,
    /// Se planta en el punto penal.
    PenaltySpot,
    /// Espera en la frontal del área.
    EdgeOfBox,
    /// Va por el rebote.
    Rebound,
    /// Ofrece el pase corto.
    ShortPass,
    /// Se queda atrás por precaución.
    StayBack,
    /// Llega en segunda ola.
    SecondWave,
}

impl SetPieceRole {
    pub const ALL: [SetPieceRole; 9] = [
        SetPieceRole::Taker,
        SetPieceRole::NearPost,
        SetPieceRole::FarPost,
        SetPieceRole::PenaltySpot,
        SetPieceRole::EdgeOfBox,
        SetPieceRole::Rebound,
        SetPieceRole::ShortPass,
        SetPieceRole::StayBack,
        SetPieceRole::SecondWave,
    ];

    /// Roles que atacan el área en un córner.
    pub const BOX_ROLES: [SetPieceRole; 6] = [
        SetPieceRole::NearPost,
        SetPieceRole::FarPost,
        SetPieceRole::PenaltySpot,
        SetPieceRole::EdgeOfBox,
        SetPieceRole::Rebound,
        SetPieceRole::SecondWave,
    ];

    /// Etiqueta corta en español.
    pub fn label(self) -> &'static str {
        match self {
            SetPieceRole::Taker => "ejecutor",
            SetPieceRole::NearPost => "primer palo",
            SetPieceRole::FarPost => "segundo palo",
            SetPieceRole::PenaltySpot => "punto penal",
            SetPieceRole::EdgeOfBox => "frontal",
            SetPieceRole::Rebound => "rebote",
            SetPieceRole::ShortPass => "pase corto",
            SetPieceRole::StayBack => "quedarse",
            SetPieceRole::SecondWave => "segunda ola",
        }
    }

    /// Nombre estable en minúsculas con guiones.
    pub fn name(self) -> &'static str {
        match self {
            SetPieceRole::Taker => "taker",
            SetPieceRole::NearPost => "near-post",
            SetPieceRole::FarPost => "far-post",
            SetPieceRole::PenaltySpot => "penalty-spot",
            SetPieceRole::EdgeOfBox => "edge-of-box",
            SetPieceRole::Rebound => "rebound",
            SetPieceRole::ShortPass => "short-pass",
            SetPieceRole::StayBack => "stay-back",
            SetPieceRole::SecondWave => "second-wave",
        }
    }

    /// Código numérico estable para serializar.
    pub fn code(self) -> u8 {
        match self {
            SetPieceRole::Taker => 1,
            SetPieceRole::NearPost => 2,
            SetPieceRole::FarPost => 3,
            SetPieceRole::PenaltySpot => 4,
            SetPieceRole::EdgeOfBox => 5,
            SetPieceRole::Rebound => 6,
            SetPieceRole::ShortPass => 7,
            SetPieceRole::StayBack => 8,
            SetPieceRole::SecondWave => 9,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        SetPieceRole::ALL
            .iter()
            .copied()
            .find(|role| role.code() == code)
    }

    /// Interpreta un nombre escrito a mano (`"near-post"`, `"primer palo"`, ...).
    pub fn from_name(name: &str) -> Option<Self> {
        let normalized = normalize_name(name);
        SetPieceRole::ALL.into_iter().find(|role| {
            normalize_name(role.name()) == normalized || normalize_name(role.label()) == normalized
        })
    }

    /// ¿Ataca el área?
    pub fn is_box(self) -> bool {
        SetPieceRole::BOX_ROLES.contains(&self)
    }
}

/// Instrucción individual que cambia el comportamiento de la IA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerDuty {
    /// Lo que pide su puesto y la táctica del equipo.
    #[default]
    Default,
    /// No se suma al ataque y se queda por precaución.
    StayBack,
    /// Sube siempre, incluso cuando la táctica lo haría esperar.
    AlwaysAttack,
    /// Marcaje al hombre asignado.
    ManMark(PlayerId),
}

impl PlayerDuty {
    pub fn label(self) -> &'static str {
        match self {
            PlayerDuty::Default => "por defecto",
            PlayerDuty::StayBack => "quedarse atrás",
            PlayerDuty::AlwaysAttack => "subir siempre",
            PlayerDuty::ManMark(_) => "marcar al hombre",
        }
    }
}

/// Órdenes de un jugador: qué hace en el juego abierto y qué rol cumple a
/// balón parado ofensivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerOrder {
    pub player: PlayerId,
    pub duty: PlayerDuty,
    pub corner_role: Option<SetPieceRole>,
    pub free_kick_role: Option<SetPieceRole>,
}

impl PlayerOrder {
    pub fn new(player: PlayerId) -> Self {
        Self {
            player,
            duty: PlayerDuty::Default,
            corner_role: None,
            free_kick_role: None,
        }
    }

    /// ¿Tiene algo configurado?
    pub fn is_empty(&self) -> bool {
        self.duty == PlayerDuty::Default
            && self.corner_role.is_none()
            && self.free_kick_role.is_none()
    }
}

/// Órdenes por jugador de un equipo. Se guardan por [`PlayerId`], así
/// sobreviven a las sustituciones, y se serializan en orden de id para que el
/// guardado sea determinista.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TeamOrders {
    orders: Vec<PlayerOrder>,
}

impl TeamOrders {
    /// Lista vacía: todo el equipo juega con las reglas generales.
    pub fn new() -> Self {
        Self::default()
    }

    /// Todas las órdenes guardadas, ordenadas por id de jugador.
    pub fn entries(&self) -> &[PlayerOrder] {
        &self.orders
    }

    pub fn len(&self) -> usize {
        self.orders.len()
    }

    pub fn is_empty(&self) -> bool {
        self.orders.is_empty()
    }

    pub fn get(&self, player: PlayerId) -> Option<&PlayerOrder> {
        self.orders
            .binary_search_by_key(&player, |order| order.player)
            .ok()
            .map(|index| &self.orders[index])
    }

    fn get_or_insert(&mut self, player: PlayerId) -> &mut PlayerOrder {
        let index = match self
            .orders
            .binary_search_by_key(&player, |order| order.player)
        {
            Ok(index) => index,
            Err(index) => {
                self.orders.insert(index, PlayerOrder::new(player));
                index
            }
        };
        &mut self.orders[index]
    }

    fn prune(&mut self, player: PlayerId) {
        if let Some(order) = self.get(player) {
            if order.is_empty() {
                self.orders.retain(|order| order.player != player);
            }
        }
    }

    pub fn duty(&self, player: PlayerId) -> PlayerDuty {
        self.get(player).map(|order| order.duty).unwrap_or_default()
    }

    pub fn corner_role(&self, player: PlayerId) -> Option<SetPieceRole> {
        self.get(player).and_then(|order| order.corner_role)
    }

    pub fn free_kick_role(&self, player: PlayerId) -> Option<SetPieceRole> {
        self.get(player).and_then(|order| order.free_kick_role)
    }

    pub fn set_duty(&mut self, player: PlayerId, duty: PlayerDuty) {
        self.get_or_insert(player).duty = duty;
        self.prune(player);
    }

    pub fn set_corner_role(&mut self, player: PlayerId, role: Option<SetPieceRole>) {
        self.get_or_insert(player).corner_role = role;
        self.prune(player);
    }

    pub fn set_free_kick_role(&mut self, player: PlayerId, role: Option<SetPieceRole>) {
        self.get_or_insert(player).free_kick_role = role;
        self.prune(player);
    }

    /// Borra las órdenes de un jugador.
    pub fn clear(&mut self, player: PlayerId) {
        self.orders.retain(|order| order.player != player);
    }

    /// Serializa a texto: `id,duty,target,corner,fk;...`.
    pub fn encode(&self) -> String {
        let mut out = String::new();
        for (index, order) in self.orders.iter().enumerate() {
            if index > 0 {
                out.push(';');
            }
            let (duty, target) = match order.duty {
                PlayerDuty::Default => (0, 0),
                PlayerDuty::StayBack => (1, 0),
                PlayerDuty::AlwaysAttack => (2, 0),
                PlayerDuty::ManMark(player) => (3, player.raw()),
            };
            out.push_str(&format!(
                "{},{},{},{},{}",
                order.player.raw(),
                duty,
                target,
                order.corner_role.map(|role| role.code()).unwrap_or(0),
                order.free_kick_role.map(|role| role.code()).unwrap_or(0),
            ));
        }
        out
    }

    /// Lee el formato de [`TeamOrders::encode`].
    pub fn decode(text: &str) -> Option<Self> {
        let mut orders = TeamOrders::new();
        let text = text.trim();
        if text.is_empty() {
            return Some(orders);
        }
        for entry in text.split(';') {
            let fields: Vec<&str> = entry.split(',').collect();
            if fields.len() != 5 {
                return None;
            }
            let player = PlayerId(parse_u32(fields[0])?);
            let duty = match parse_u8(fields[1])? {
                0 => PlayerDuty::Default,
                1 => PlayerDuty::StayBack,
                2 => PlayerDuty::AlwaysAttack,
                3 => PlayerDuty::ManMark(PlayerId(parse_u32(fields[2])?)),
                _ => return None,
            };
            let corner_role = match parse_u8(fields[3])? {
                0 => None,
                code => Some(SetPieceRole::from_code(code)?),
            };
            let free_kick_role = match parse_u8(fields[4])? {
                0 => None,
                code => Some(SetPieceRole::from_code(code)?),
            };
            let mut order = PlayerOrder::new(player);
            order.duty = duty;
            order.corner_role = corner_role;
            order.free_kick_role = free_kick_role;
            if !order.is_empty() {
                orders.orders.push(order);
            }
        }
        orders.orders.sort_by_key(|order| order.player);
        orders.orders.dedup_by_key(|order| order.player);
        Some(orders)
    }
}

fn parse_u32(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

/// Normaliza un nombre para comparar: minúsculas, sin acentos y con guiones.
fn normalize_name(name: &str) -> String {
    name.to_lowercase()
        .replace(['á', 'à', 'ä'], "a")
        .replace(['é', 'è', 'ë'], "e")
        .replace(['í', 'ì', 'ï'], "i")
        .replace(['ó', 'ò', 'ö'], "o")
        .replace(['ú', 'ù', 'ü'], "u")
        .chars()
        .map(|c| if c == ' ' || c == '_' { '-' } else { c })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::PlayerId;

    #[test]
    fn pressing_levels_round_trip_through_values() {
        for level in PressingLevel::ALL {
            assert_eq!(PressingLevel::from_u8(level.value()), level);
        }
        assert_eq!(PressingLevel::from_u8(0), PressingLevel::Low);
        assert_eq!(PressingLevel::from_u8(50), PressingLevel::Medium);
        assert_eq!(PressingLevel::from_u8(100), PressingLevel::High);
        assert!(PressingLevel::High.factor() > PressingLevel::Medium.factor());
        assert!(PressingLevel::Medium.factor() > PressingLevel::Low.factor());
    }

    #[test]
    fn presets_are_distinct_and_ordered_as_documented() {
        let high_press = TacticalPreset::HighPress.instructions();
        let catenaccio = TacticalPreset::Catenaccio.instructions();
        let tiki = TacticalPreset::TikiTaka.instructions();
        let counter = TacticalPreset::CounterAttack.instructions();
        assert!(high_press.defensive_line > catenaccio.defensive_line);
        assert!(high_press.offside_trap && !catenaccio.offside_trap);
        assert_eq!(tiki.style, PlayingStyle::Possession);
        assert_eq!(counter.style, PlayingStyle::Counter);
        assert!(counter.tempo > tiki.tempo, "el contragolpe juega más directo");
        assert!(high_press.tackle_aggression > tiki.tackle_aggression);
        // Todos los presets documentados existen y son distintos.
        for (i, a) in TacticalPreset::ALL.iter().enumerate() {
            for b in TacticalPreset::ALL.iter().skip(i + 1) {
                assert_ne!(a.instructions(), b.instructions(), "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn preset_names_parse_with_accents_and_separators() {
        for preset in TacticalPreset::ALL {
            assert_eq!(TacticalPreset::from_name(preset.name()), Some(preset));
        }
        assert_eq!(
            TacticalPreset::from_name("Presión Alta"),
            Some(TacticalPreset::HighPress)
        );
        assert_eq!(
            TacticalPreset::from_name("contraataque"),
            Some(TacticalPreset::CounterAttack)
        );
        assert_eq!(TacticalPreset::from_name("nada"), None);
    }

    #[test]
    fn instructions_round_trip_through_tactics() {
        let mut tactics = Tactics::default();
        let instructions = TacticalPreset::HighPress.instructions();
        instructions.apply_to_tactics(&mut tactics);
        let back = TeamInstructions::from_tactics(&tactics);
        assert_eq!(back.pressing, instructions.pressing);
        assert_eq!(back.defensive_line, instructions.defensive_line);
        assert_eq!(back.width, instructions.width);
        assert_eq!(back.tempo, instructions.tempo);
        assert_eq!(back.offside_trap, instructions.offside_trap);
    }

    #[test]
    fn match_plan_keeps_each_team_instructions() {
        let plan = MatchPlan::from_presets(TacticalPreset::TikiTaka, TacticalPreset::Catenaccio);
        assert_eq!(plan.team(0), plan.home);
        assert_eq!(plan.team(1), plan.away);
        assert_eq!(plan.home.style, PlayingStyle::Possession);
        assert_eq!(plan.away.style, PlayingStyle::Counter);
        assert_eq!(plan.team(2), plan.away, "fuera de rango cae en el visitante");
    }

    #[test]
    fn summary_mentions_every_instruction() {
        let text = TacticalPreset::HighPress.instructions().summary();
        for needle in ["presión", "línea", "amplitud", "ritmo", "estilo", "marcaje", "trampa", "entradas", "apoyo", "fluidez"] {
            assert!(text.contains(needle), "falta {needle} en {text}");
        }
    }

    #[test]
    fn attack_support_levels_scale_joiners_and_corner_runners() {
        assert_eq!(support_joiners(1), 2);
        assert_eq!(support_joiners(2), 4);
        assert_eq!(support_joiners(3), 6);
        assert_eq!(support_joiners(0), support_joiners(1), "se acota abajo");
        assert_eq!(support_joiners(200), support_joiners(3), "se acota arriba");
        assert_eq!(corner_box_runners(1), 3);
        assert_eq!(corner_box_runners(2), 5);
        assert_eq!(corner_box_runners(3), 6);
        for level in 1..3 {
            assert!(support_joiners(level) < support_joiners(level + 1));
            assert!(corner_box_runners(level) < corner_box_runners(level + 1));
        }
        // El nivel se deriva de la actitud clásica y es monótono.
        assert_eq!(attack_support_from_attacking(20), 1);
        assert_eq!(attack_support_from_attacking(50), 2);
        assert_eq!(attack_support_from_attacking(90), 3);
        // Los presets documentados usan niveles distintos.
        assert_eq!(TacticalPreset::Catenaccio.instructions().support_level(), 1);
        assert_eq!(TacticalPreset::HighPress.instructions().support_level(), 3);
        assert!(TacticalPreset::TikiTaka.instructions().fluidity_factor() > 0.5);
    }

    #[test]
    fn instructions_codec_round_trips() {
        for preset in TacticalPreset::ALL {
            let instructions = preset.instructions();
            let back = TeamInstructions::decode(&instructions.encode()).expect("decodifica");
            assert_eq!(back, instructions, "preset {preset:?}");
        }
        assert_eq!(TeamInstructions::decode("v1"), None);
        assert_eq!(TeamInstructions::decode("basura"), None);
        assert_eq!(
            TeamInstructions::decode("v1,50,50,50,50,9,0,0,50,2,50"),
            None,
            "estilo inválido"
        );
    }

    #[test]
    fn team_orders_store_roles_and_round_trip() {
        let a = PlayerId(7);
        let b = PlayerId(3);
        let mut orders = TeamOrders::new();
        assert!(orders.is_empty());
        orders.set_duty(a, PlayerDuty::ManMark(b));
        orders.set_corner_role(a, Some(SetPieceRole::NearPost));
        orders.set_free_kick_role(b, Some(SetPieceRole::EdgeOfBox));
        orders.set_duty(b, PlayerDuty::StayBack);
        assert_eq!(orders.duty(a), PlayerDuty::ManMark(b));
        assert_eq!(orders.corner_role(a), Some(SetPieceRole::NearPost));
        assert_eq!(orders.free_kick_role(b), Some(SetPieceRole::EdgeOfBox));
        // Las entradas quedan ordenadas por id para guardar determinista.
        let ids: Vec<u32> = orders.entries().iter().map(|o| o.player.raw()).collect();
        assert_eq!(ids, vec![3, 7]);
        let back = TeamOrders::decode(&orders.encode()).expect("decodifica");
        assert_eq!(back, orders);
        // Volver a un valor neutro borra la entrada.
        orders.set_duty(a, PlayerDuty::Default);
        orders.set_corner_role(a, None);
        assert_eq!(orders.len(), 1);
        // Texto vacío = equipo sin órdenes; texto roto = error.
        assert_eq!(TeamOrders::decode(""), Some(TeamOrders::new()));
        assert_eq!(TeamOrders::decode("7,9,0,0,0"), None);
        assert_eq!(TeamOrders::decode("7,0,0"), None);
    }

    #[test]
    fn set_piece_roles_parse_names_and_codes() {
        for role in SetPieceRole::ALL {
            assert_eq!(SetPieceRole::from_code(role.code()), Some(role));
            assert_eq!(SetPieceRole::from_name(role.name()), Some(role));
            assert_eq!(SetPieceRole::from_name(role.label()), Some(role));
        }
        assert_eq!(
            SetPieceRole::from_name("Primer Palo"),
            Some(SetPieceRole::NearPost)
        );
        assert_eq!(SetPieceRole::from_name("nada"), None);
        assert!(SetPieceRole::NearPost.is_box());
        assert!(SetPieceRole::SecondWave.is_box());
        assert!(!SetPieceRole::Taker.is_box());
        assert!(!SetPieceRole::StayBack.is_box());
        assert_eq!(SetPieceRole::BOX_ROLES.len(), 6);
    }

    #[test]
    fn header_rating_rewards_height_physical_and_finishing() {
        let base = header_rating(180, 60, 60);
        assert!(header_rating(195, 60, 60) > base, "más alto gana");
        assert!(header_rating(180, 90, 60) > base, "más físico gana");
        assert!(header_rating(180, 60, 90) > base, "mejor definición gana");
        assert!(header_rating(160, 20, 20) < base);
    }

    #[test]
    fn a_taller_stronger_player_reaches_higher() {
        let base = aerial_reach(180, 60, 60);
        assert!(aerial_reach(195, 60, 60) > base, "más alto llega más arriba");
        assert!(aerial_reach(180, 90, 60) > base, "más físico salta más");
        assert!(aerial_reach(180, 60, 90) > base, "más explosivo salta más");
        assert!(aerial_reach(160, 20, 20) < base);
        // Un jugador de 1,80 m llega a unos 2,2 m con el salto incluido.
        assert!((2.0..2.6).contains(&base), "alcance razonable: {base}");
    }

    #[test]
    fn aerial_skill_rewards_jump_physical_and_technique() {
        let base = aerial_skill(180, 60, 60, 60, 60);
        assert!(aerial_skill(195, 60, 60, 60, 60) > base, "más alto gana");
        assert!(aerial_skill(180, 90, 60, 60, 60) > base, "más físico gana");
        assert!(aerial_skill(180, 60, 90, 60, 60) > base, "más explosivo gana");
        assert!(aerial_skill(180, 60, 60, 90, 60) > base, "mejor cabeceo gana");
        assert!(aerial_skill(180, 60, 60, 60, 90) > base, "más técnica gana");
        assert!(aerial_skill(160, 20, 20, 20, 20) < base);
    }

    #[test]
    fn the_better_and_closer_player_wins_more_aerial_duels() {
        // Iguales: si el rival llega más cerca, mi chance baja.
        let rival_close = aerial_duel_share(60.0, 60.0, 0.3);
        let rival_far = aerial_duel_share(60.0, 60.0, 2.4);
        assert!(rival_close < rival_far, "cerca {rival_close} vs lejos {rival_far}");
        // Y desde el otro lado: estar cerca da ventaja.
        assert!(aerial_duel_share(60.0, 60.0, 2.4) > 0.5 - 0.05);
        // Mejor habilidad gana más.
        assert!(aerial_duel_share(90.0, 40.0, 1.0) > aerial_duel_share(40.0, 90.0, 1.0));
        // Nunca es una certeza.
        assert!(aerial_duel_share(100.0, 0.0, 0.0) < 1.0);
        assert!(aerial_duel_share(0.0, 100.0, 2.5) > 0.0);
    }

    #[test]
    fn aerial_action_cascades_from_own_box_to_chest_to_header() {
        let near_goal = 18.0f32;
        let far = 48.0f32;
        let no_mate = f32::INFINITY;
        let mate = 12.0f32;
        // En el área propia, despeje.
        assert_eq!(
            aerial_action(false, true, 5.0, 1.4, 80.0, far, mate),
            AerialAction::DefensiveHeader
        );
        // En campo rival y cerca del arco: cabezazo al arco, incluso a media
        // altura (remate).
        assert_eq!(
            aerial_action(true, false, 4.0, 2.0, 70.0, near_goal, no_mate),
            AerialAction::AttackingHeader
        );
        // Lejos del arco, media altura, con espacio y técnica: se baja con el
        // pecho.
        assert_eq!(
            aerial_action(true, false, 4.0, 1.4, 70.0, far, no_mate),
            AerialAction::ChestControl
        );
        // Con un rival encima no hay tiempo de bajar el balón: si hay
        // compañero a distancia de pase, se la juega con la cabeza.
        assert_eq!(
            aerial_action(true, false, 0.8, 1.4, 70.0, far, mate),
            AerialAction::PassHeader
        );
        // Poca técnica: no arriesga el control; con compañero, pase de cabeza;
        // sin compañero, despeja.
        assert_eq!(
            aerial_action(true, false, 4.0, 1.4, 20.0, far, mate),
            AerialAction::PassHeader
        );
        assert_eq!(
            aerial_action(true, false, 4.0, 1.4, 20.0, far, no_mate),
            AerialAction::DefensiveHeader
        );
        // En campo propio sin área: despeje si no hay compañero; pase de cabeza
        // si lo hay.
        assert_eq!(
            aerial_action(false, false, 4.0, 2.0, 70.0, far, no_mate),
            AerialAction::DefensiveHeader
        );
        assert_eq!(
            aerial_action(false, false, 4.0, 2.0, 70.0, far, mate),
            AerialAction::PassHeader
        );
    }

    #[test]
    fn aerial_duel_is_a_parametric_contest() {
        // Iguales y en la misma posición: 50/50.
        let equal = AerialDuel::resolve(
            AerialCandidate::new(60.0, 0.5, 0.2),
            AerialCandidate::new(60.0, 0.5, 0.2),
            1.2,
        );
        assert_eq!(equal.param_diff, 0.0);
        assert!((equal.first_win - 0.5).abs() < 1e-4);
        assert_eq!(equal.position_edge, 0.0);

        // La diferencia de parámetro se acota a 20 y sube la probabilidad.
        let better = AerialDuel::resolve(
            AerialCandidate::new(90.0, 0.5, 0.2),
            AerialCandidate::new(30.0, 0.5, 0.2),
            1.2,
        );
        assert_eq!(better.param_diff, 20.0);
        assert!(better.first_win > 0.8, "{}", better.first_win);
        // Un balón alto pesa menos que uno normal: misma diferencia, menos ventaja.
        let diff = (
            AerialCandidate::new(78.0, 0.5, 0.2),
            AerialCandidate::new(70.0, 0.5, 0.2),
        );
        let high = AerialDuel::resolve(diff.0, diff.1, 2.5);
        let normal = AerialDuel::resolve(diff.0, diff.1, 1.0);
        assert!(high.first_win < normal.first_win);

        // Posición: con habilidades iguales, el que llega antes gana más.
        let closer = AerialDuel::resolve(
            AerialCandidate::new(60.0, 0.2, 0.1),
            AerialCandidate::new(60.0, 1.2, 0.5),
            1.2,
        );
        assert!(closer.position_edge > 0.0);
        assert!(closer.first_win > 0.5);
        let farther = AerialDuel::resolve(
            AerialCandidate::new(60.0, 1.2, 0.5),
            AerialCandidate::new(60.0, 0.2, 0.1),
            1.2,
        );
        assert!(farther.position_edge < 0.0);
        assert!(farther.first_win < 0.5);

        // Primer contacto: con una diferencia grande se decide sin sorteo.
        let edge = AerialDuel::resolve(
            AerialCandidate::new(95.0, 0.5, 0.2),
            AerialCandidate::new(60.0, 0.5, 0.2),
            1.2,
        );
        assert!(edge.first_contact);
        assert_eq!(edge.winner(0.999), 0);
        assert_eq!(edge.winner(0.0), 0);
    }

    #[test]
    fn ten_thousand_aerial_duels_average_even_and_favor_the_better() {
        use rb_core::rng::Rng;
        let mut rng = Rng::new(7);
        let mut even = 0u32;
        let mut better = 0u32;
        for _ in 0..10_000 {
            // Ruido mínimo: dos jugadores equivalentes.
            let a = AerialCandidate::new(60.0 + rng.range_f32(-1.0, 1.0), 0.5, 0.2);
            let b = AerialCandidate::new(60.0 + rng.range_f32(-1.0, 1.0), 0.5, 0.2);
            if AerialDuel::resolve(a, b, 1.2).winner(rng.next_f32()) == 0 {
                even += 1;
            }
            // Uno claramente mejor, sin llegar al margen de primer contacto.
            let c = AerialCandidate::new(70.0, 0.5, 0.2);
            let d = AerialCandidate::new(64.0, 0.5, 0.2);
            if AerialDuel::resolve(c, d, 1.2).winner(rng.next_f32()) == 0 {
                better += 1;
            }
        }
        let even_pct = even as f32 / 100.0;
        let better_pct = better as f32 / 100.0;
        assert!((45.0..=55.0).contains(&even_pct), "igualdad: {even_pct}%");
        assert!(better_pct > 60.0, "el mejor gana más: {better_pct}%");
    }
}
