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
//!
//! La `MatchTeam::tactics` de [`rb_data`] sigue mandando sobre presión,
//! línea, amplitud, ritmo y trampa: el panel de tácticas del juego puede
//! editarlas en vivo y el motor las superpone a las instrucciones base. El
//! estilo, el marcaje y la agresividad de entradas son específicos de estas
//! instrucciones.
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

use rb_data::Tactics;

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

    /// Resumen legible para reportes y documentación.
    pub fn summary(self) -> String {
        format!(
            "presión {}, línea {}, amplitud {}, ritmo {}, estilo {}, marcaje {}, trampa {}, entradas {}",
            self.pressing.label(),
            self.defensive_line,
            self.width,
            self.tempo,
            self.style.label(),
            self.marking.label(),
            if self.offside_trap { "sí" } else { "no" },
            self.tackle_aggression,
        )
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

#[cfg(test)]
mod tests {
    use super::*;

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
        for needle in ["presión", "línea", "amplitud", "ritmo", "estilo", "marcaje", "trampa", "entradas"] {
            assert!(text.contains(needle), "falta {needle} en {text}");
        }
    }
}
