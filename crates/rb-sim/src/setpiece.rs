//! Ejecutor de una pelota parada: quién puede sacarla y con qué habilidad.
//!
//! El motor arma la pelota parada con un ejecutor por defecto (el mejor
//! asignado, el arquero en el saque de arco, el más cercano en el penal) pero
//! durante la ventana de decisión el humano puede cambiarlo. Este módulo define
//! la habilidad relevante de cada tipo de reinicio y la ficha del ejecutor que
//! consume la app para dibujar la lista.

use rb_data::{Attributes, PlayerId};

use crate::engine::RestartKind;

/// Hasta esta distancia al arco el remate directo es la opción destacada de un
/// tiro libre. Es una recomendación del panel: la opción existe siempre.
pub const FREE_KICK_SHOT_COMFORT: f32 = 32.0;

/// Acción que el ejecutor puede elegir en una pelota parada.
///
/// Es la lista que la app usa para armar el panel de controles: no queda
/// limitada a un par fijo de botones (antes un tiro libre lejano sólo ofrecía
/// centro y pase, y no había forma de patear al arco).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetPieceAction {
    /// Remate directo al arco (tiro libre).
    Shot,
    /// Centro al área (córner o tiro libre largo).
    Cross,
    /// Pase corto a un compañero.
    Pass,
    /// Lateral con las manos.
    ThrowIn,
    /// Saque largo del arquero.
    LongKick,
    /// Saque corto del arquero.
    ShortKick,
    /// Remate de penal.
    Penalty,
}

impl SetPieceAction {
    /// Nombre corto de la acción.
    pub fn label(self) -> &'static str {
        match self {
            SetPieceAction::Shot => "Remate",
            SetPieceAction::Cross => "Centro",
            SetPieceAction::Pass => "Pase",
            SetPieceAction::ThrowIn => "Lateral",
            SetPieceAction::LongKick => "Despeje",
            SetPieceAction::ShortKick => "Pase corto",
            SetPieceAction::Penalty => "Remate",
        }
    }

    /// Código estable (guardado o para claves de UI).
    pub fn code(self) -> &'static str {
        match self {
            SetPieceAction::Shot => "shot",
            SetPieceAction::Cross => "cross",
            SetPieceAction::Pass => "pass",
            SetPieceAction::ThrowIn => "throw-in",
            SetPieceAction::LongKick => "long-kick",
            SetPieceAction::ShortKick => "short-kick",
            SetPieceAction::Penalty => "penalty",
        }
    }

    /// Tecla sugerida para el panel (la app puede remapearla).
    pub fn key_hint(self) -> &'static str {
        match self {
            SetPieceAction::Shot | SetPieceAction::ThrowIn => "X",
            SetPieceAction::Cross => "O",
            SetPieceAction::Pass
            | SetPieceAction::ShortKick
            | SetPieceAction::Penalty
            | SetPieceAction::LongKick => "A",
        }
    }
}

/// Una opción disponible en el panel de pelota parada.
///
/// `highlighted` marca la recomendada (en un tiro libre, el remate al arco en
/// distancias cortas/medias y el centro cuando el arco queda lejos). Las demás
/// siguen disponibles: el panel no limita lo que se puede hacer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetPieceOption {
    pub action: SetPieceAction,
    /// Rótulo del botón.
    pub label: &'static str,
    /// Explicación corta.
    pub detail: &'static str,
    /// Tecla sugerida.
    pub key_hint: &'static str,
    /// Se puede ejecutar ahora.
    pub available: bool,
    /// Es la opción recomendada.
    pub highlighted: bool,
    /// En un indirecto, el remate no puede ser gol sin un toque previo.
    pub requires_touch: bool,
    /// La potencia cargada cambia el resultado.
    pub power_chargeable: bool,
    /// La mira apunta al arco (en vez de al área).
    pub aims_at_goal: bool,
}

impl SetPieceOption {
    fn new(action: SetPieceAction, label: &'static str, detail: &'static str) -> Self {
        SetPieceOption {
            action,
            label,
            detail,
            key_hint: action.key_hint(),
            available: true,
            highlighted: false,
            requires_touch: false,
            power_chargeable: false,
            aims_at_goal: false,
        }
    }

    /// La acción es un remate al arco con mira y potencia.
    fn shot(mut self) -> Self {
        self.power_chargeable = true;
        self.aims_at_goal = true;
        self
    }

    fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }

    fn requires_touch(mut self, requires_touch: bool) -> Self {
        self.requires_touch = requires_touch;
        self
    }
}

/// Opciones de una pelota parada según el tipo de jugada, la distancia al arco
/// del que ejecuta y si el tiro libre es indirecto.
///
/// La lista es completa: la app dibuja un botón por opción y ninguna queda
/// afuera por la distancia.
pub fn options_for_restart(
    kind: RestartKind,
    distance_to_goal: f32,
    indirect: bool,
) -> Vec<SetPieceOption> {
    let distance = if distance_to_goal.is_finite() {
        distance_to_goal.max(0.0)
    } else {
        0.0
    };
    match kind {
        RestartKind::Kickoff => vec![SetPieceOption::new(
            SetPieceAction::Pass,
            "Pase",
            "iniciar jugada",
        )],
        RestartKind::ThrowIn => vec![SetPieceOption::new(
            SetPieceAction::ThrowIn,
            "Lateral",
            "apuntá y cargá",
        )],
        RestartKind::GoalKick => vec![
            SetPieceOption::new(SetPieceAction::LongKick, "Despeje largo", "mantener: potencia"),
            SetPieceOption::new(SetPieceAction::ShortKick, "Pase al pie", "compañero corto"),
        ],
        RestartKind::Corner => vec![SetPieceOption::new(
            SetPieceAction::Cross,
            "Centro al área",
            "la mira elige la zona",
        )],
        RestartKind::FreeKick => {
            // El remate al arco siempre está: corto, medio o lejos. En
            // distancias cortas/medias es el destacado; lejos, el centro.
            let shot = if indirect {
                SetPieceOption::new(
                    SetPieceAction::Shot,
                    "Remate al arco (indirecto)",
                    "no vale gol directo: hay que tocar antes",
                )
                .shot()
                .requires_touch(true)
            } else {
                SetPieceOption::new(
                    SetPieceAction::Shot,
                    "Remate al arco",
                    "mira al arco · mantener: potencia",
                )
                .shot()
            };
            let near = distance <= FREE_KICK_SHOT_COMFORT;
            vec![
                shot.highlighted(near),
                SetPieceOption::new(
                    SetPieceAction::Cross,
                    "Centro al área",
                    "busca el cabeceo · la mira elige la zona",
                )
                .highlighted(!near),
                SetPieceOption::new(SetPieceAction::Pass, "Pase corto", "al compañero más cercano"),
            ]
        }
        RestartKind::Penalty => vec![SetPieceOption::new(
            SetPieceAction::Penalty,
            "Rematar",
            "mantener: potencia",
        )
        .shot()],
    }
}

/// Escala del error de puntería de un tiro libre según la habilidad (1..99).
///
/// 1 es el error de un remate normal; menos de 1 es más preciso. Un especialista
/// (99) reparte la mitad que un jugador flojo (1).
pub fn free_kick_spread_scale(rating: u8) -> f32 {
    let skill = rating.clamp(1, 99) as f32 / 99.0;
    1.35 - skill * 0.75
}

/// Comba lateral que imprime un tiro libre: más habilidad, más curva con el
/// mismo apuntado y potencia.
pub fn free_kick_curve(rating: u8, aim_offset: f32, power: f32) -> f32 {
    let skill = rating.clamp(1, 99) as f32 / 99.0;
    let aim = aim_offset.clamp(-1.0, 1.0);
    let power = power.clamp(0.0, 1.0);
    -aim * (2.0 + power * 4.0) * (0.4 + skill * 0.9)
}

/// Habilidad relevante para ejecutar cada tipo de pelota parada.
///
/// Coincide con lo que el jugador siente al sacar: un lateral es un pase, un
/// tiro libre un remate, un córner un centro, el saque de arco la distribución
/// del arquero y el penal la definición.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetPieceSkill {
    /// Lateral: pase.
    Pass,
    /// Tiro libre: remate.
    Shot,
    /// Córner: centro.
    Corner,
    /// Saque de arco: distribución.
    GoalKick,
    /// Penal: definición.
    Penalty,
}

impl SetPieceSkill {
    /// Todas las habilidades, en el orden de los tipos de reinicio.
    pub const ALL: [SetPieceSkill; 5] = [
        SetPieceSkill::Pass,
        SetPieceSkill::Shot,
        SetPieceSkill::Corner,
        SetPieceSkill::GoalKick,
        SetPieceSkill::Penalty,
    ];

    /// Habilidad que importa para ejecutar `kind`. `None` en el saque inicial,
    /// que no es una pelota parada con ejecutor elegible.
    pub fn for_restart(kind: RestartKind) -> Option<SetPieceSkill> {
        match kind {
            RestartKind::ThrowIn => Some(SetPieceSkill::Pass),
            RestartKind::FreeKick => Some(SetPieceSkill::Shot),
            RestartKind::Corner => Some(SetPieceSkill::Corner),
            RestartKind::GoalKick => Some(SetPieceSkill::GoalKick),
            RestartKind::Penalty => Some(SetPieceSkill::Penalty),
            RestartKind::Kickoff => None,
        }
    }

    /// Nombre corto en español para el HUD.
    pub fn label(self) -> &'static str {
        match self {
            SetPieceSkill::Pass => "pase",
            SetPieceSkill::Shot => "remate",
            SetPieceSkill::Corner => "córner",
            SetPieceSkill::GoalKick => "saque de arco",
            SetPieceSkill::Penalty => "penal",
        }
    }

    /// Código estable (guardado o para claves de UI).
    pub fn code(self) -> &'static str {
        match self {
            SetPieceSkill::Pass => "pass",
            SetPieceSkill::Shot => "shot",
            SetPieceSkill::Corner => "corner",
            SetPieceSkill::GoalKick => "goal-kick",
            SetPieceSkill::Penalty => "penalty",
        }
    }

    /// Puntaje 1..99 de la habilidad relevante del jugador.
    ///
    /// El saque de arco pesa distinto en el arquero (su manejo) que en un
    /// jugador de campo (su pase), porque el gesto es distinto.
    pub fn rating(self, attributes: &Attributes, is_goalkeeper: bool) -> u8 {
        let a = attributes;
        let v = |x: u8| x as f32;
        let score = match self {
            SetPieceSkill::Pass => v(a.passing) * 0.60 + v(a.vision) * 0.30 + v(a.ball_control) * 0.10,
            SetPieceSkill::Shot => v(a.shooting) * 0.60 + v(a.finishing) * 0.20 + v(a.vision) * 0.20,
            SetPieceSkill::Corner => {
                v(a.passing) * 0.60 + v(a.vision) * 0.25 + v(a.ball_control) * 0.15
            }
            SetPieceSkill::GoalKick => {
                if is_goalkeeper {
                    v(a.gk_handling) * 0.45 + v(a.passing) * 0.35 + v(a.vision) * 0.20
                } else {
                    v(a.passing) * 0.55 + v(a.vision) * 0.30 + v(a.ball_control) * 0.15
                }
            }
            SetPieceSkill::Penalty => {
                v(a.finishing) * 0.55 + v(a.shooting) * 0.35 + v(a.physical) * 0.10
            }
        };
        score.round().clamp(1.0, 99.0) as u8
    }
}

/// Un ejecutor elegible de la pelota parada en curso, tal como lo consume la
/// app: quién es, qué habilidad se le mide y cuánto saca.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetPieceTaker {
    /// Índice en la plantilla del equipo.
    pub index: usize,
    /// Identidad estable del jugador.
    pub player: PlayerId,
    /// Habilidad relevante del tipo de reinicio.
    pub skill: SetPieceSkill,
    /// Puntaje 1..99 en esa habilidad.
    pub rating: u8,
    /// Es el arquero (sólo aparece en saques de arco).
    pub is_goalkeeper: bool,
    /// Es el ejecutor actual.
    pub is_current: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attributes() -> Attributes {
        Attributes {
            passing: 80,
            vision: 70,
            ball_control: 60,
            shooting: 50,
            finishing: 90,
            physical: 40,
            gk_handling: 30,
            ..Attributes::default()
        }
    }

    #[test]
    fn every_restart_maps_to_its_skill() {
        assert_eq!(SetPieceSkill::for_restart(RestartKind::ThrowIn), Some(SetPieceSkill::Pass));
        assert_eq!(SetPieceSkill::for_restart(RestartKind::FreeKick), Some(SetPieceSkill::Shot));
        assert_eq!(SetPieceSkill::for_restart(RestartKind::Corner), Some(SetPieceSkill::Corner));
        assert_eq!(
            SetPieceSkill::for_restart(RestartKind::GoalKick),
            Some(SetPieceSkill::GoalKick)
        );
        assert_eq!(
            SetPieceSkill::for_restart(RestartKind::Penalty),
            Some(SetPieceSkill::Penalty)
        );
        assert_eq!(SetPieceSkill::for_restart(RestartKind::Kickoff), None);
        // Cada habilidad tiene etiqueta y código propios.
        for (i, skill) in SetPieceSkill::ALL.iter().enumerate() {
            assert!(!skill.label().is_empty());
            assert!(!skill.code().is_empty());
            for other in &SetPieceSkill::ALL[i + 1..] {
                assert_ne!(skill.code(), other.code());
            }
        }
    }

    #[test]
    fn rating_uses_the_relevant_attribute() {
        let a = attributes();
        // El penal mira la definición (90), no el pase (80).
        assert!(SetPieceSkill::Penalty.rating(&a, false) > SetPieceSkill::Shot.rating(&a, false));
        // El pase mira passing/vision: 80*0.6 + 70*0.3 + 60*0.1 = 75.
        assert_eq!(SetPieceSkill::Pass.rating(&a, false), 75);
        // En el saque de arco el arquero pesa por su manejo.
        let mut keeper = attributes();
        keeper.gk_handling = 95;
        assert!(
            SetPieceSkill::GoalKick.rating(&keeper, true)
                > SetPieceSkill::GoalKick.rating(&keeper, false)
        );
    }

    // -- opciones por tipo de jugada -------------------------------------

    #[test]
    fn every_restart_offers_at_least_one_action() {
        for kind in [
            RestartKind::Kickoff,
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            let options = options_for_restart(kind, 30.0, false);
            assert!(!options.is_empty(), "{kind:?} sin opciones");
            // Sin acciones repetidas y con texto completo.
            for (i, option) in options.iter().enumerate() {
                assert!(!option.label.is_empty());
                assert!(!option.detail.is_empty());
                assert!(!option.key_hint.is_empty());
                assert!(!option.action.code().is_empty());
                assert!(!option.action.label().is_empty());
                assert!(option.available);
                for other in &options[i + 1..] {
                    assert_ne!(option.action, other.action, "{kind:?} repite acción");
                }
            }
            // A lo sumo una opción destacada.
            assert!(options.iter().filter(|o| o.highlighted).count() <= 1);
        }
    }

    #[test]
    fn a_free_kick_always_offers_the_direct_shot_at_goal() {
        // Incluso desde 37 m (la captura del usuario) y desde cualquier distancia.
        for distance in [5.0, 12.0, 18.0, 25.0, 32.0, 37.0, 45.0, 60.0] {
            let options = options_for_restart(RestartKind::FreeKick, distance, false);
            let shot = options
                .iter()
                .find(|o| o.action == SetPieceAction::Shot)
                .unwrap_or_else(|| panic!("sin remate al arco a {distance} m"));
            assert!(shot.available);
            assert!(shot.aims_at_goal, "la mira apunta al arco");
            assert!(shot.power_chargeable, "la potencia se carga");
            assert!(!shot.requires_touch);
            // Centro y pase siguen estando.
            assert!(options.iter().any(|o| o.action == SetPieceAction::Cross));
            assert!(options.iter().any(|o| o.action == SetPieceAction::Pass));
        }
    }

    #[test]
    fn short_and_medium_free_kicks_highlight_the_shot() {
        for distance in [8.0, 18.0, 25.0, FREE_KICK_SHOT_COMFORT] {
            let options = options_for_restart(RestartKind::FreeKick, distance, false);
            let shot = options
                .iter()
                .find(|o| o.action == SetPieceAction::Shot)
                .unwrap();
            assert!(shot.highlighted, "a {distance} m el remate es lo destacado");
        }
        let far = options_for_restart(RestartKind::FreeKick, FREE_KICK_SHOT_COMFORT + 8.0, false);
        let shot = far
            .iter()
            .find(|o| o.action == SetPieceAction::Shot)
            .unwrap();
        let cross = far
            .iter()
            .find(|o| o.action == SetPieceAction::Cross)
            .unwrap();
        assert!(!shot.highlighted);
        assert!(cross.highlighted, "lejos se destaca el centro");
        // Pero el remate lejano sigue disponible.
        assert!(shot.available);
    }

    #[test]
    fn an_indirect_free_kick_offers_the_shot_with_a_touch_warning() {
        let options = options_for_restart(RestartKind::FreeKick, 25.0, true);
        let shot = options
            .iter()
            .find(|o| o.action == SetPieceAction::Shot)
            .unwrap();
        assert!(shot.available, "la acción existe también en indirecto");
        assert!(shot.requires_touch, "no puede ser gol directo");
        assert!(shot.detail.contains("tocar") || shot.label.contains("indirecto"));
        // Un tiro libre directo no lleva la advertencia.
        let direct = options_for_restart(RestartKind::FreeKick, 25.0, false);
        assert!(!direct
            .iter()
            .find(|o| o.action == SetPieceAction::Shot)
            .unwrap()
            .requires_touch);
    }

    #[test]
    fn free_kick_skill_improves_precision_and_curve() {
        // Más habilidad, menos error de puntería.
        assert!(free_kick_spread_scale(99) < free_kick_spread_scale(60));
        assert!(free_kick_spread_scale(60) < free_kick_spread_scale(1));
        assert!(free_kick_spread_scale(1) > 0.0);
        // Más habilidad, más comba con el mismo gesto.
        let low = free_kick_curve(30, 0.8, 0.7);
        let high = free_kick_curve(95, 0.8, 0.7);
        assert!(high.abs() > low.abs());
        // La comba cambia de signo con el lado apuntado.
        assert!(free_kick_curve(90, 0.8, 0.7) * free_kick_curve(90, -0.8, 0.7) < 0.0);
        // Sin apuntado lateral no hay comba.
        assert_eq!(free_kick_curve(90, 0.0, 0.7), 0.0);
    }
}
