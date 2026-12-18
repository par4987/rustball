//! Posicionamiento por situación: la forma del bloque cambia según lo que
//! pide la jugada (ataque organizado, contra, saque de arco, tiro libre,
//! córner, defensa replegada, banda), al estilo de los selectores y las
//! tablas de IA de PES 2017.
//!
//! La evidencia de PES que inspira el modelo está en
//! `docs/PES_POSICIONAMIENTO.md`: PES separa la posición base por contexto
//! (`basePosition.o`, `spaceRun.o`, `defenceMark.o`), tiene guías numéricas
//! distintas por balón parado (`setplayGuideGoalKick.o`,
//! `setplayGuideFreeKickNear/Middle/Far.o`, `setplayGuideCornerKick.o`) y sus
//! selectores deciden con predicados de situación (`IsCounter`,
//! `IsChanceCounter`, `BaseTransKind`, `FormationRole`, `CheckSetplayKind`).
//!
//! Todo acá son funciones puras: el motor les pasa el estado ya medido y se
//! pueden probar de forma determinista sin simular un partido.

use rb_core::math::Vec2;
use rb_data::PositionLine;

use crate::engine::RestartKind;
use crate::geometry::PitchGeometry;
use crate::player::MatchTeam;
use crate::tactics::{PlayingStyle, TeamInstructions};

/// Contexto de juego que decide la forma del bloque.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Situation {
    /// Saque inicial: cada equipo en su mitad, sin urgencia.
    Kickoff,
    /// Ataque armado: el equipo tiene el balón y el rival está replegado.
    OrganisedAttack,
    /// Contraataque: el equipo acaba de recuperar y ataca rápido.
    CounterAttack,
    /// Defensa organizada: sin balón, con el rival en campo propio.
    OrganisedDefence,
    /// Defensa replegada: el balón está cerca del arco propio.
    DeepDefence,
    /// Saque de arco propio (el equipo ejecuta).
    OwnGoalKick,
    /// Saque de arco rival (el equipo presiona la salida).
    RivalGoalKick,
    /// Tiro libre propio.
    OwnFreeKick,
    /// Tiro libre rival: barrera y coberturas.
    RivalFreeKick,
    /// Córner propio: todos al área.
    OwnCorner,
    /// Córner rival: marcas y coberturas.
    RivalCorner,
    /// Lateral propio.
    OwnThrowIn,
    /// Lateral rival.
    RivalThrowIn,
    /// Penal.
    Penalty,
}

impl Situation {
    /// ¿Es una reanudación de balón parado (incluye saque inicial)?
    pub fn is_restart(self) -> bool {
        matches!(
            self,
            Situation::Kickoff
                | Situation::OwnGoalKick
                | Situation::RivalGoalKick
                | Situation::OwnFreeKick
                | Situation::RivalFreeKick
                | Situation::OwnCorner
                | Situation::RivalCorner
                | Situation::OwnThrowIn
                | Situation::RivalThrowIn
                | Situation::Penalty
        )
    }

    /// ¿El equipo tiene el balón (o lo va a poner en juego)?
    pub fn has_ball(self) -> bool {
        matches!(
            self,
            Situation::OrganisedAttack
                | Situation::CounterAttack
                | Situation::OwnGoalKick
                | Situation::OwnFreeKick
                | Situation::OwnCorner
                | Situation::OwnThrowIn
        )
    }

    /// Etiqueta corta en español, para métricas y depuración.
    pub fn label(self) -> &'static str {
        match self {
            Situation::Kickoff => "saque inicial",
            Situation::OrganisedAttack => "ataque organizado",
            Situation::CounterAttack => "contraataque",
            Situation::OrganisedDefence => "defensa organizada",
            Situation::DeepDefence => "defensa replegada",
            Situation::OwnGoalKick => "saque de arco propio",
            Situation::RivalGoalKick => "saque de arco rival",
            Situation::OwnFreeKick => "tiro libre propio",
            Situation::RivalFreeKick => "tiro libre rival",
            Situation::OwnCorner => "córner propio",
            Situation::RivalCorner => "córner rival",
            Situation::OwnThrowIn => "lateral propio",
            Situation::RivalThrowIn => "lateral rival",
            Situation::Penalty => "penal",
        }
    }
}

/// Lo que el motor sabe de la jugada en el momento de ubicar a un jugador.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SituationInput {
    /// Reanudación en curso: tipo y equipo que la ejecuta.
    pub restart: Option<(RestartKind, usize)>,
    /// Equipo que se está ubicando (0 o 1).
    pub team: usize,
    /// El equipo tiene la posesión.
    pub has_possession: bool,
    /// El equipo está en ventana de contraataque (recién recuperó).
    pub counter_active: bool,
    /// Avance del balón respecto del centro, en la dirección de ataque del
    /// equipo y en metros: negativo = cerca del arco propio.
    pub ball_advance: f32,
    /// Costado del balón, -1 (izquierda) .. 1 (derecha), relativo al eje largo.
    pub ball_side: f32,
}

/// Distancia (m) al arco propio por debajo de la cual la defensa se considera
/// replegada. En PES los selectores de contra usan rectángulos negativos
/// (`CheckInRect -25 -18`, `-36 -20`) relativos a la jugada; acá se toma un
/// umbral de campo propio equivalente.
pub const DEEP_DEFENCE_ADVANCE: f32 = -25.0;

/// Clasifica la situación de un equipo. Orden de prioridad (como una cascada
/// de selector): reanudación > contra > ataque/defensa > profundidad.
pub fn classify(input: &SituationInput) -> Situation {
    if let Some((kind, taking)) = input.restart {
        let ours = taking == input.team.min(1);
        return match kind {
            RestartKind::Kickoff => Situation::Kickoff,
            RestartKind::GoalKick => {
                if ours {
                    Situation::OwnGoalKick
                } else {
                    Situation::RivalGoalKick
                }
            }
            RestartKind::Corner => {
                if ours {
                    Situation::OwnCorner
                } else {
                    Situation::RivalCorner
                }
            }
            RestartKind::FreeKick => {
                if ours {
                    Situation::OwnFreeKick
                } else {
                    Situation::RivalFreeKick
                }
            }
            RestartKind::ThrowIn => {
                if ours {
                    Situation::OwnThrowIn
                } else {
                    Situation::RivalThrowIn
                }
            }
            RestartKind::Penalty => Situation::Penalty,
        };
    }
    if input.has_possession {
        if input.counter_active {
            Situation::CounterAttack
        } else {
            Situation::OrganisedAttack
        }
    } else if input.ball_advance < DEEP_DEFENCE_ADVANCE {
        Situation::DeepDefence
    } else {
        Situation::OrganisedDefence
    }
}

/// Ajustes de forma que se aplican sobre la formación base.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeTuning {
    /// Desplazamiento del bloque en la dirección de ataque, en metros.
    pub depth: f32,
    /// Multiplicador de amplitud lateral (1.0 = igual).
    pub width: f32,
    /// Estiramiento vertical alrededor del centro del bloque (1.0 = igual,
    /// < 1 junta las líneas, > 1 las separa).
    pub line_stretch: f32,
    /// Cuánto se corre el bloque hacia el lado del balón (0..1).
    pub lateral_pull: f32,
    /// Cuánto se juntan las líneas hacia la altura del balón (0..1).
    pub compact: f32,
}

impl ShapeTuning {
    /// Sin cambios: así se comporta el equipo en situaciones neutras.
    pub const NEUTRAL: ShapeTuning = ShapeTuning {
        depth: 0.0,
        width: 1.0,
        line_stretch: 1.0,
        lateral_pull: 0.0,
        compact: 0.0,
    };

    /// ¿Es exactamente la forma neutra? (permite saltear el cálculo caro).
    pub fn is_neutral(self) -> bool {
        self == ShapeTuning::NEUTRAL
    }
}

impl Default for ShapeTuning {
    fn default() -> Self {
        ShapeTuning::NEUTRAL
    }
}

/// Forma del bloque según la situación y las instrucciones del equipo.
///
/// Los valores son deliberadamente moderados (metros, no decenas de metros):
/// el objetivo es que la estructura se lea como natural, no que se rompa.
pub fn shape_for(situation: Situation, instructions: &TeamInstructions) -> ShapeTuning {
    let style = instructions.style;
    let pressing = instructions.pressing.factor();
    let support = (instructions.attack_support as f32 - 1.0) / 2.0; // 0..1
    match situation {
        Situation::Kickoff => ShapeTuning::NEUTRAL,
        // Ataque armado: el bloque acompaña y se estira para dar opciones.
        Situation::OrganisedAttack => ShapeTuning {
            depth: 1.0 + support * 0.8,
            width: match style {
                PlayingStyle::Possession => 1.05,
                PlayingStyle::Counter => 0.99,
                PlayingStyle::Balanced => 1.03,
            },
            line_stretch: 1.0 + support * 0.02,
            lateral_pull: 0.08,
            compact: 0.0,
        },
        // Contra: vertical y angosto, con la delantera lanzada.
        Situation::CounterAttack => ShapeTuning {
            depth: if style == PlayingStyle::Counter { 3.5 } else { 2.5 },
            width: 0.96,
            line_stretch: 1.12,
            lateral_pull: 0.03,
            compact: 0.0,
        },
        // Defensa organizada: bloque junto, orientado al balón.
        Situation::OrganisedDefence => ShapeTuning {
            depth: (pressing - 1.0) * 1.5,
            width: 0.99,
            line_stretch: 0.98,
            lateral_pull: 0.1,
            compact: 0.02,
        },
        // Defensa replegada: bloque bajo y corto, mucha cobertura central.
        Situation::DeepDefence => ShapeTuning {
            depth: -2.5,
            width: 0.94,
            line_stretch: 0.9,
            lateral_pull: 0.08,
            compact: 0.06,
        },
        // Saque de arco propio: salida ancha y escalonada.
        Situation::OwnGoalKick => ShapeTuning {
            depth: -3.0,
            width: 1.18,
            line_stretch: 1.06,
            lateral_pull: 0.0,
            compact: 0.0,
        },
        // Saque de arco rival: línea alta para presionar la salida.
        Situation::RivalGoalKick => ShapeTuning {
            depth: 4.5 + (pressing - 1.0) * 2.0,
            width: 0.94,
            line_stretch: 0.9,
            lateral_pull: 0.1,
            compact: 0.05,
        },
        // Tiro libre propio: acercar al ejecutor y escalonar el área.
        Situation::OwnFreeKick => ShapeTuning {
            depth: 2.5,
            width: 0.98,
            line_stretch: 1.05,
            lateral_pull: 0.05,
            compact: 0.0,
        },
        // Tiro libre rival: compactos, barrera y coberturas.
        Situation::RivalFreeKick => ShapeTuning {
            depth: -3.0,
            width: 0.85,
            line_stretch: 0.8,
            lateral_pull: 0.06,
            compact: 0.12,
        },
        // Córner propio: todos pisan el área, poca amplitud.
        Situation::OwnCorner => ShapeTuning {
            depth: 4.0,
            width: 0.9,
            line_stretch: 1.08,
            lateral_pull: 0.0,
            compact: 0.05,
        },
        // Córner rival: bloque en el área y el borde.
        Situation::RivalCorner => ShapeTuning {
            depth: -4.0,
            width: 0.9,
            line_stretch: 0.78,
            lateral_pull: 0.04,
            compact: 0.12,
        },
        // Lateral propio: abrir opciones alrededor del lanzador.
        Situation::OwnThrowIn => ShapeTuning {
            depth: 1.0,
            width: 1.1,
            line_stretch: 1.0,
            lateral_pull: 0.25,
            compact: 0.0,
        },
        // Lateral rival: cerrar líneas de pase.
        Situation::RivalThrowIn => ShapeTuning {
            depth: -0.5,
            width: 0.95,
            line_stretch: 0.9,
            lateral_pull: 0.3,
            compact: 0.05,
        },
        // Penal: todos fuera del área esperando el rebote.
        Situation::Penalty => ShapeTuning {
            depth: 1.0,
            width: 0.9,
            line_stretch: 0.85,
            lateral_pull: 0.0,
            compact: 0.0,
        },
    }
}

/// Distancias medias entre líneas y tamaño del bloque, en metros y en
/// coordenadas "de ataque" (más grande = más adelante).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LineMetrics {
    /// Altura media de la línea defensiva (sin arquero).
    pub defensive_line: f32,
    /// Altura media de la línea de medios.
    pub midfield_line: f32,
    /// Altura media de la línea de ataque.
    pub attacking_line: f32,
    /// Separación defensa-medio.
    pub defence_to_midfield: f32,
    /// Separación medio-ataque.
    pub midfield_to_attack: f32,
    /// Largo del equipo (de la línea más atrás a la más adelantada).
    pub team_length: f32,
    /// Ancho del equipo (dispersión lateral).
    pub team_width: f32,
    /// Centro de gravedad del bloque.
    pub centroid: Vec2,
}

/// Calcula las métricas del bloque a partir de posiciones y líneas.
///
/// `attacking_dir` es la dirección de ataque del equipo (+1 o -1) y se usa
/// para expresar la altura como "avance" positivo hacia el arco rival.
pub fn line_metrics_from(
    players: impl Iterator<Item = (Vec2, PositionLine)>,
    attacking_dir: f32,
) -> LineMetrics {
    line_metrics_from_pitch(players, attacking_dir, PitchGeometry::STANDARD)
}

/// Igual que [`line_metrics_from`] pero con la cancha del partido: en un
/// formato reducido el centro del campo no está en x = 52.5.
pub fn line_metrics_from_pitch(
    players: impl Iterator<Item = (Vec2, PositionLine)>,
    attacking_dir: f32,
    pitch: PitchGeometry,
) -> LineMetrics {
    let dir = if attacking_dir >= 0.0 { 1.0 } else { -1.0 };
    let center_x = pitch.center().x;
    let mut lines: [Vec<f32>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let mut advances: Vec<f32> = Vec::new();
    let mut laterals: Vec<f32> = Vec::new();
    let mut sum = Vec2::ZERO;
    let mut count = 0u32;
    for (pos, line) in players {
        let advance = (pos.x - center_x) * dir;
        match line {
            PositionLine::Goalkeeper => continue,
            PositionLine::Defense => lines[0].push(advance),
            PositionLine::Midfield => lines[1].push(advance),
            PositionLine::Attack => lines[2].push(advance),
        }
        advances.push(advance);
        laterals.push(pos.y);
        sum += pos;
        count += 1;
    }
    let mean = |values: &[f32]| -> f32 {
        if values.is_empty() {
            0.0
        } else {
            values.iter().sum::<f32>() / values.len() as f32
        }
    };
    let defensive_line = mean(&lines[0]);
    let midfield_line = mean(&lines[1]);
    let attacking_line = mean(&lines[2]);
    let (mut min_a, mut max_a) = (f32::MAX, f32::MIN);
    let (mut min_l, mut max_l) = (f32::MAX, f32::MIN);
    for a in &advances {
        min_a = min_a.min(*a);
        max_a = max_a.max(*a);
    }
    for l in &laterals {
        min_l = min_l.min(*l);
        max_l = max_l.max(*l);
    }
    LineMetrics {
        defensive_line,
        midfield_line,
        attacking_line,
        defence_to_midfield: midfield_line - defensive_line,
        midfield_to_attack: attacking_line - midfield_line,
        team_length: if advances.is_empty() {
            0.0
        } else {
            max_a - min_a
        },
        team_width: if laterals.is_empty() {
            0.0
        } else {
            max_l - min_l
        },
        centroid: if count == 0 {
            Vec2::ZERO
        } else {
            sum / count as f32
        },
    }
}

/// Métricas del bloque de un equipo en cancha (sin arqueros).
pub fn team_line_metrics(team: &MatchTeam) -> LineMetrics {
    line_metrics_from_pitch(
        team.on_pitch()
            .filter(|(_, p)| !p.is_goalkeeper())
            .map(|(_, p)| (p.pos, p.position.line())),
        team.attacking_dir,
        team.pitch,
    )
}

/// Cuántos jugadores de campo están lejos de la posición que les da su puesto
/// en la formación base (más de `tolerance_m` metros).
pub fn players_out_of_position(team: &MatchTeam, tolerance_m: f32) -> usize {
    team.on_pitch()
        .filter(|(_, p)| !p.is_goalkeeper())
        .filter(|(_, p)| p.pos.distance(team.formation_base(p)) > tolerance_m)
        .count()
}

/// Opciones de pase para el portador: compañeros en cancha a distancia
/// jugable, ni encima ni muy por detrás del portador, y con la línea de pase
/// libre de rivales (un rival a menos de `lane_clearance_m` del segmento la
/// corta).
pub fn pass_options(team: &MatchTeam, rival: &MatchTeam, carrier: usize, max_distance: f32) -> usize {
    let Some(carrier_player) = team.players.get(carrier) else {
        return 0;
    };
    if !carrier_player.on_pitch || carrier_player.sent_off {
        return 0;
    }
    let from = carrier_player.pos;
    let dir = team.attacking_dir;
    team.players
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            *i != carrier
                && p.on_pitch
                && !p.sent_off
                && p.pos.distance(from) <= max_distance
                && p.pos.distance(from) >= 2.0
                // No se pasa hacia atrás más de 5 m salvo al arquero.
                && ((p.pos.x - from.x) * dir >= -5.0 || p.is_goalkeeper())
                && rival
                    .players
                    .iter()
                    .filter(|q| q.on_pitch && !q.sent_off)
                    .all(|q| point_segment_distance(q.pos, from, p.pos) > 1.4)
        })
        .count()
}

/// Distancia de un punto al segmento `a`-`b`.
pub fn point_segment_distance(point: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len_sq = ab.dot(ab);
    if len_sq <= f32::EPSILON {
        return point.distance(a);
    }
    let t = ((point - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    point.distance(a + ab * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> SituationInput {
        SituationInput {
            restart: None,
            team: 0,
            has_possession: false,
            counter_active: false,
            ball_advance: 0.0,
            ball_side: 0.0,
        }
    }

    #[test]
    fn a_restart_wins_over_the_open_play_state() {
        let mut i = input();
        i.has_possession = true;
        i.restart = Some((RestartKind::GoalKick, 1));
        assert_eq!(classify(&i), Situation::RivalGoalKick);
        i.restart = Some((RestartKind::GoalKick, 0));
        assert_eq!(classify(&i), Situation::OwnGoalKick);
        i.restart = Some((RestartKind::Corner, 0));
        assert_eq!(classify(&i), Situation::OwnCorner);
        i.restart = Some((RestartKind::FreeKick, 1));
        assert_eq!(classify(&i), Situation::RivalFreeKick);
    }

    #[test]
    fn possession_and_counter_pick_the_attack_context() {
        let mut i = input();
        i.has_possession = true;
        assert_eq!(classify(&i), Situation::OrganisedAttack);
        i.counter_active = true;
        assert_eq!(classify(&i), Situation::CounterAttack);
    }

    #[test]
    fn a_ball_near_our_goal_means_deep_defence() {
        let mut i = input();
        assert_eq!(classify(&i), Situation::OrganisedDefence);
        i.ball_advance = DEEP_DEFENCE_ADVANCE - 1.0;
        assert_eq!(classify(&i), Situation::DeepDefence);
    }

    #[test]
    fn counter_shape_is_deeper_and_narrower_than_the_organised_attack() {
        let instructions = TeamInstructions::default();
        let organised = shape_for(Situation::OrganisedAttack, &instructions);
        let counter = shape_for(Situation::CounterAttack, &instructions);
        assert!(counter.depth > organised.depth);
        assert!(counter.width < organised.width);
        assert!(counter.line_stretch > organised.line_stretch);
    }

    #[test]
    fn deep_defence_compacts_and_drops_the_block() {
        let instructions = TeamInstructions::default();
        let neutral = shape_for(Situation::Kickoff, &instructions);
        let deep = shape_for(Situation::DeepDefence, &instructions);
        assert_eq!(neutral, ShapeTuning::NEUTRAL);
        assert!(deep.depth < 0.0);
        assert!(deep.line_stretch < 0.95);
        assert!(deep.width < 1.0);
    }

    #[test]
    fn goal_kick_shapes_differ_by_side() {
        let instructions = TeamInstructions::default();
        let own = shape_for(Situation::OwnGoalKick, &instructions);
        let rival = shape_for(Situation::RivalGoalKick, &instructions);
        assert!(own.width > 1.0, "la salida se abre");
        assert!(rival.depth > 0.0, "la presión rival sube");
        assert!(rival.line_stretch < 1.0, "la presión junta líneas");
    }

    #[test]
    fn metrics_separate_the_lines_in_attack_coordinates() {
        // Equipo atacando hacia la derecha (+1): defensor 20, medio 40, delantero 60.
        let players = vec![
            (Vec2::new(20.0, 34.0), PositionLine::Defense),
            (Vec2::new(40.0, 20.0), PositionLine::Midfield),
            (Vec2::new(60.0, 34.0), PositionLine::Attack),
        ];
        let m = line_metrics_from(players.into_iter(), 1.0);
        assert!((m.defensive_line - (20.0 - 52.5)).abs() < 0.01);
        assert!((m.defence_to_midfield - 20.0).abs() < 0.01);
        assert!((m.midfield_to_attack - 20.0).abs() < 0.01);
        assert!((m.team_length - 40.0).abs() < 0.01);
        assert!((m.team_width - 14.0).abs() < 0.01);
    }

    #[test]
    fn metrics_are_mirrored_for_the_other_attacking_direction() {
        // El mismo equipo atacando hacia la izquierda (-1): las alturas se
        // invierten de signo pero las distancias entre líneas no cambian.
        let players = vec![
            (Vec2::new(85.0, 34.0), PositionLine::Defense),
            (Vec2::new(65.0, 20.0), PositionLine::Midfield),
            (Vec2::new(45.0, 34.0), PositionLine::Attack),
        ];
        let m = line_metrics_from(players.into_iter(), -1.0);
        assert!((m.defence_to_midfield - 20.0).abs() < 0.01);
        assert!((m.midfield_to_attack - 20.0).abs() < 0.01);
        assert!(m.defensive_line < m.midfield_line);
        assert!(m.midfield_line < m.attacking_line);
    }

    #[test]
    fn point_to_segment_handles_ends_and_middle() {
        let a = Vec2::new(0.0, 0.0);
        let b = Vec2::new(10.0, 0.0);
        assert!((point_segment_distance(Vec2::new(5.0, 3.0), a, b) - 3.0).abs() < 0.01);
        assert!((point_segment_distance(Vec2::new(-4.0, 0.0), a, b) - 4.0).abs() < 0.01);
        assert!((point_segment_distance(Vec2::new(14.0, 0.0), a, b) - 4.0).abs() < 0.01);
    }
}
