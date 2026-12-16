//! Fallos puros de las reglas (Ley 12): mano, DOGSO y juego peligroso.
//!
//! Estas funciones no dependen del estado del partido ni del RNG: reciben las
//! observaciones relevantes (altura, distancia, gesto, posición) y devuelven una
//! evaluación. El motor decide después con una tirada de dados. Así las reglas
//! se pueden probar de forma determinista.

use rb_core::math::Vec2;

// ---------------------------------------------------------------------------
// Mano (Ley 12)
// ---------------------------------------------------------------------------

/// Altura de la axila de un jugador adulto (m): es el límite que fija la Ley
/// 12.1 entre el brazo (mano) y el hombro (contacto permitido).
pub const AXILLA_HEIGHT: f32 = 1.4;

/// Observaciones de un balón que llega a la altura del cuerpo de un jugador de
/// campo. El modelo es una aproximación simple de brazo/cuerpo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandballSituation {
    /// Altura del balón sobre el césped (m).
    pub ball_height: f32,
    /// Distancia horizontal del balón al jugador (m).
    pub ball_distance: f32,
    /// Velocidad del balón hacia el jugador (m/s).
    pub ball_speed_towards: f32,
    /// Velocidad del jugador hacia el balón (m/s).
    pub player_speed_towards_ball: f32,
    /// Brazo despegado del cuerpo: 0 = pegado, 1 = totalmente extendido.
    pub arm_extension: f32,
    /// Ángulo entre el balón y la mirada del jugador (radianes): 0 = de frente,
    /// PI/2 = desde el costado.
    pub approach_angle: f32,
    /// Está saltando (duelo aéreo): los brazos suben y el alcance crece.
    pub jumping: bool,
    /// Está en barrida.
    pub sliding: bool,
    /// Está estirándose (arquero).
    pub diving: bool,
    /// Cubre el balón con el cuerpo entre él y un rival.
    pub shielding: bool,
    /// Altura de la axila del jugador (m): por encima, el contacto es hombro.
    pub axilla_height: f32,
    /// El brazo está por encima del hombro: el cuerpo queda antinaturalmente
    /// más grande (Ley 12.1).
    pub arm_above_shoulder: bool,
    /// El balón llega desviado por el propio cuerpo del jugador (muslo, pecho,
    /// cabeza o pie): si el brazo está pegado, el toque es inevitable.
    pub deflected_off_self: bool,
}

impl Default for HandballSituation {
    fn default() -> Self {
        Self {
            ball_height: 1.0,
            ball_distance: 0.6,
            ball_speed_towards: 8.0,
            player_speed_towards_ball: 0.0,
            arm_extension: 0.25,
            approach_angle: 0.0,
            jumping: false,
            sliding: false,
            diving: false,
            shielding: false,
            axilla_height: AXILLA_HEIGHT,
            arm_above_shoulder: false,
            deflected_off_self: false,
        }
    }
}

impl HandballSituation {
    /// El contacto es con el hombro, no con el brazo: por encima de la axila y
    /// sin el brazo levantado por encima del hombro (Ley 12.1).
    pub fn is_shoulder_contact(&self) -> bool {
        self.ball_height > self.axilla_height.max(0.5) && !self.arm_above_shoulder
    }
}

/// Evaluación de la mano: primero si el balón toca el brazo y después, si
/// toca, qué probabilidad hay de que sea una infracción (deliberada o en
/// posición antinatural).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandballAssessment {
    /// Probabilidad de que el balón toque mano o brazo (0..1).
    pub contact: f32,
    /// Probabilidad condicional de que ese toque sea infracción (0..1).
    pub offense: f32,
}

impl HandballAssessment {
    pub const NONE: Self = Self {
        contact: 0.0,
        offense: 0.0,
    };

    /// Probabilidad de que el toque termine en mano sancionable.
    pub fn called(&self) -> f32 {
        self.contact * self.offense
    }
}

/// Qué se cobra por un balón que llega a la altura del brazo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandballDecision {
    /// El balón no toca la mano o el brazo: se juega con el cuerpo.
    None,
    /// Toca la mano pero en posición natural y sin intención: no es infracción.
    Incidental,
    /// Mano deliberada o en posición claramente antinatural: se cobra.
    Deliberate,
}

/// Altura máxima a la que puede llegar la mano según el gesto.
fn hand_top_reach(situation: &HandballSituation) -> f32 {
    let top: f32 = if situation.jumping {
        2.6
    } else if situation.sliding {
        1.15
    } else if situation.diving {
        2.1
    } else {
        2.25
    };
    // Un brazo levantado por encima del hombro llega más alto (y es
    // antinatural: el cuerpo queda más grande, Ley 12.1).
    if situation.arm_above_shoulder {
        top.max(2.75)
    } else {
        top
    }
}

/// Peso de la altura del balón: la zona natural de la mano va de la cintura al
/// hombro; por debajo del muslo o por encima del alcance decae.
fn hand_height_factor(height: f32, top: f32) -> f32 {
    let bottom = 0.18;
    if height < bottom || height > top {
        return 0.0;
    }
    // Zona cómoda de la mano: 0.55..1.75 m.
    let lower = ((height - bottom) / (0.55 - bottom)).clamp(0.0, 1.0);
    let upper = if top > 1.75 {
        ((top - height) / (top - 1.75)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    lower.sqrt() * upper.sqrt()
}

/// Evalúa un balón cerca del brazo de un jugador de campo.
pub fn assess_handball(situation: &HandballSituation) -> HandballAssessment {
    let extension = situation.arm_extension.clamp(0.0, 1.0);
    let top = hand_top_reach(situation);
    let height = hand_height_factor(situation.ball_height, top);
    if height <= 0.0 {
        return HandballAssessment::NONE;
    }
    // Alcance del brazo: pegado al cuerpo llega poco; extendido, casi todo el
    // radio de control del jugador.
    let arm_reach = 0.5 + extension * 0.95;
    if situation.ball_distance > arm_reach {
        return HandballAssessment::NONE;
    }
    // Desvío del propio cuerpo sobre un brazo pegado: el contacto es
    // inevitable y no es mano (Ley 12.1).
    if situation.deflected_off_self && extension <= 0.3 && !situation.arm_above_shoulder {
        return HandballAssessment::NONE;
    }
    let proximity =
        1.0 - 0.55 * (situation.ball_distance / arm_reach).clamp(0.0, 1.0);
    let ball_towards = (situation.ball_speed_towards / 14.0).clamp(0.0, 1.0);
    // Contacto: el brazo está en el camino del balón. Un balón lento deja
    // tiempo a apartar el brazo; uno rápido no.
    let contact = ((0.32 + 0.22 * ball_towards)
        * height
        * proximity
        * (0.85 + 0.3 * extension))
        .clamp(0.0, 0.9);

    // La zona del hombro no es mano: el balón toca el cuerpo por encima de la
    // axila mientras el brazo no esté levantado de más.
    if situation.is_shoulder_contact() {
        return HandballAssessment {
            contact,
            offense: 0.0,
        };
    }

    // Intención: brazo despegado, movimiento hacia el balón y gesto que abre
    // los brazos suben la probabilidad; cubrir el balón o un balón a quemarropa
    // la bajan.
    let mut offense: f32 = 0.12;
    offense += extension * 0.48;
    offense += (situation.player_speed_towards_ball / 5.0).clamp(0.0, 1.0) * 0.28;
    if situation.jumping {
        offense += 0.10;
    }
    if situation.sliding {
        offense += 0.08;
    }
    if situation.diving {
        offense += 0.10;
    }
    if situation.approach_angle > 1.2 {
        // Viene desde el costado o por detrás: no lo ve venir.
        offense += 0.08;
    }
    if situation.shielding {
        offense -= 0.18;
    }
    if situation.ball_speed_towards > 15.0 {
        // A quemarropa no hay tiempo de reacción: se presume involuntaria.
        offense -= 0.16;
    }
    // Brazo por encima del hombro: el cuerpo agrandado de forma antinatural se
    // cobra aunque el jugador no esté mirando el balón.
    if situation.arm_above_shoulder {
        offense = offense.max(0.92);
    }
    // Brazo bien abierto: el volumen del cuerpo crece y la mano se cobra.
    if extension > 0.6 {
        offense = offense.max(0.75);
    }
    offense = if offense <= 0.0 {
        0.0
    } else {
        offense.clamp(0.02, 0.95)
    };

    HandballAssessment { contact, offense }
}

/// Resuelve el toque con dos tiradas: una de contacto y otra de intención.
pub fn handball_decision(
    situation: &HandballSituation,
    contact_roll: f32,
    intent_roll: f32,
) -> HandballDecision {
    let assessment = assess_handball(situation);
    if contact_roll >= assessment.contact {
        return HandballDecision::None;
    }
    if intent_roll < assessment.offense {
        HandballDecision::Deliberate
    } else {
        HandballDecision::Incidental
    }
}

// ---------------------------------------------------------------------------
// DOGSO: ocasión manifiesta de gol (Ley 12)
// ---------------------------------------------------------------------------

use crate::geometry::GOAL_WIDTH;

/// Umbral del score a partir del cual se considera ocasión manifiesta de gol.
pub const DOGSO_THRESHOLD: f32 = 0.5;

/// Score 0..1 de "ocasión manifiesta de gol" para un atacante con el balón.
///
/// Combina distancia al arco, ángulo de remate, dirección de la carrera,
/// control del balón, defensores que cubren y posición del arquero.
pub fn dogso_score(
    attacker: Vec2,
    heading: Vec2,
    goal: Vec2,
    has_control: bool,
    keeper: Option<Vec2>,
    defenders: &[Vec2],
) -> f32 {
    if !has_control {
        return 0.0;
    }
    let to_goal = goal - attacker;
    let distance = to_goal.length();
    if distance < 1.0 || distance > 40.0 {
        return 0.0;
    }
    let aim = to_goal.normalized_or(Vec2::X);

    // Dirección: correr hacia el arco suma; de espaldas al arco no hay ocasión.
    let speed = heading.length();
    let direction = if speed > 0.2 {
        heading / speed
    } else {
        aim
    };
    let dir_factor = (0.5 + 0.5 * direction.dot(aim)).clamp(0.0, 1.0);
    if dir_factor < 0.25 {
        return 0.0;
    }

    // Ángulo de remate: el ancho del arco que se ve desde la posición.
    let side = aim.perp();
    let half = GOAL_WIDTH / 2.0;
    let post_a = (goal + side * half - attacker).normalized_or(aim);
    let post_b = (goal - side * half - attacker).normalized_or(aim);
    let angle = post_a.dot(post_b).clamp(-1.0, 1.0).acos();
    let angle_factor = (angle / 0.35).clamp(0.0, 1.0);

    // Distancia: más cerca, más manifiesta.
    let distance_factor = (1.0 - distance / 50.0).clamp(0.12, 1.0);

    // Defensores: los que están por delante del balón y cerca de la línea
    // balón-arco cubren la ocasión.
    let mut cover = 0.0f32;
    for defender in defenders {
        let rel = *defender - attacker;
        let ahead = rel.dot(aim);
        if ahead > 0.0 {
            let lateral = (rel - aim * ahead).length();
            if lateral < 3.0 && ahead < distance + 3.0 {
                cover += 1.0;
            } else if lateral < 9.0 && ahead < distance {
                cover += 0.5;
            }
        }
        // Un marcador encima también estorba, aunque venga de atrás.
        if defender.distance(attacker) < 2.5 {
            cover += 0.6;
        }
    }
    let defender_factor = 1.0 / (1.0 + 0.55 * cover.min(2.5));

    // Arquero: está en el arco (lo esperable) o fuera de posición.
    let keeper_factor = match keeper {
        None => 1.1,
        Some(keeper_pos) => {
            let keeper_to_goal = keeper_pos.distance(goal);
            let keeper_to_attacker = keeper_pos.distance(attacker);
            if keeper_to_attacker < 2.5 {
                0.55
            } else if keeper_to_goal > 8.0 {
                // Sale lejos: el arco queda más expuesto, pero el arquero tapa.
                0.8
            } else {
                0.9
            }
        }
    };

    (distance_factor * angle_factor * dir_factor * defender_factor * keeper_factor)
        .clamp(0.0, 1.0)
}

/// ¿El score alcanza para ocasión manifiesta de gol?
pub fn is_dogso(score: f32) -> bool {
    score >= DOGSO_THRESHOLD
}

// ---------------------------------------------------------------------------
// Mano que niega un gol (Ley 12)
// ---------------------------------------------------------------------------

/// ¿La mano cortó un balón que iba a entrar al arco?
///
/// Proyecta la trayectoria del balón desde el punto de la mano hasta el plano
/// del arco: si cruza la línea dentro de los tres palos, por debajo del
/// travesaño y en menos de [`HAND_BALL_GOAL_TIME`] segundos, la mano negó un
/// gol (roja). Es una lectura geométrica determinista: no depende del RNG.
pub fn handball_denies_goal(
    spot: Vec2,
    velocity: Vec2,
    height: f32,
    vertical_velocity: f32,
    gravity: f32,
    goal: Vec2,
) -> bool {
    /// Tiempo máximo de vuelo que se considera un balón que "iba al arco".
    const HAND_BALL_GOAL_TIME: f32 = 2.5;
    /// Velocidad mínima para que la trayectoria signifique una ocasión real.
    const HAND_BALL_MIN_SPEED: f32 = 6.0;
    if velocity.length() < HAND_BALL_MIN_SPEED || velocity.x.abs() < 0.5 {
        return false;
    }
    let dx = goal.x - spot.x;
    if dx.signum() != velocity.x.signum() {
        return false;
    }
    let time = dx / velocity.x;
    if !(0.0..=HAND_BALL_GOAL_TIME).contains(&time) {
        return false;
    }
    let cross_y = spot.y + velocity.y * time;
    if !crate::geometry::in_goal_mouth(cross_y) {
        return false;
    }
    let cross_height = height + vertical_velocity * time - 0.5 * gravity.max(0.0) * time * time;
    cross_height <= crate::geometry::GOAL_HEIGHT + 0.3
}

// ---------------------------------------------------------------------------
// Juego peligroso (Ley 12)
// ---------------------------------------------------------------------------

/// Pie alto: el balón viene a la altura de la cabeza y hay un rival al lado.
/// Devuelve true si se sanciona tiro libre indirecto.
pub fn high_foot_dangerous(ball_height: f32, opponent_distance: f32, roll: f32) -> bool {
    if ball_height < 1.2 || opponent_distance > 1.4 {
        return false;
    }
    let height_risk = ((ball_height - 1.2) / 1.0).clamp(0.0, 1.0);
    let closeness = (1.0 - opponent_distance / 1.4).clamp(0.0, 1.0);
    let risk = height_risk * closeness * 0.55;
    roll < risk
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- Mano ---------------------------------------------------------------

    #[test]
    fn natural_low_arm_is_not_an_offense() {
        let situation = HandballSituation {
            ball_distance: 0.4,
            arm_extension: 0.05,
            ball_speed_towards: 10.0,
            shielding: true,
            ..Default::default()
        };
        let assessment = assess_handball(&situation);
        assert!(assessment.contact > 0.0);
        assert!(
            assessment.offense < 0.4,
            "brazo pegado al cuerpo: {}",
            assessment.offense
        );
        assert_eq!(
            handball_decision(&situation, 0.0, 0.6),
            HandballDecision::Incidental
        );
    }

    #[test]
    fn extended_arm_moving_to_the_ball_is_deliberate() {
        let situation = HandballSituation {
            arm_extension: 0.95,
            player_speed_towards_ball: 5.0,
            ball_speed_towards: 8.0,
            ..Default::default()
        };
        let assessment = assess_handball(&situation);
        assert!(
            assessment.offense > 0.7,
            "brazo extendido y en movimiento: {}",
            assessment.offense
        );
        assert_eq!(
            handball_decision(&situation, 0.0, 0.5),
            HandballDecision::Deliberate
        );
    }

    #[test]
    fn more_extension_never_lowers_the_offense_probability() {
        let mut previous = -1.0;
        for step in 0..=10 {
            let situation = HandballSituation {
                arm_extension: step as f32 / 10.0,
                ..Default::default()
            };
            let offense = assess_handball(&situation).offense;
            assert!(offense >= previous, "debe crecer con la extensión");
            previous = offense;
        }
    }

    #[test]
    fn ball_out_of_reach_or_too_high_never_touches_the_hand() {
        // Demasiado alto, sin salto.
        let high = HandballSituation {
            ball_height: 2.6,
            ..Default::default()
        };
        assert_eq!(assess_handball(&high), HandballAssessment::NONE);
        assert_eq!(
            handball_decision(&high, 0.0, 0.0),
            HandballDecision::None
        );
        // El mismo balón con salto sí puede tocar el brazo.
        let jumping = HandballSituation {
            ball_height: 2.45,
            jumping: true,
            arm_extension: 0.8,
            ..Default::default()
        };
        assert!(assess_handball(&jumping).contact > 0.0);
        // Demasiado lejos.
        let far = HandballSituation {
            ball_distance: 2.5,
            ..Default::default()
        };
        assert_eq!(assess_handball(&far), HandballAssessment::NONE);
    }

    #[test]
    fn point_blank_fast_ball_is_presumed_involuntary() {
        let slow = HandballSituation {
            arm_extension: 0.6,
            ball_speed_towards: 5.0,
            ..Default::default()
        };
        let fast = HandballSituation {
            ball_speed_towards: 25.0,
            ..slow
        };
        assert!(
            assess_handball(&fast).offense < assess_handball(&slow).offense,
            "un balón a quemarropa deja menos tiempo de reacción"
        );
    }

    #[test]
    fn sliding_hand_has_a_lower_top_reach() {
        let standing = HandballSituation {
            ball_height: 1.9,
            arm_extension: 0.7,
            ..Default::default()
        };
        let sliding = HandballSituation {
            sliding: true,
            ..standing
        };
        assert!(assess_handball(&standing).contact > 0.0);
        assert_eq!(assess_handball(&sliding), HandballAssessment::NONE);
    }

    #[test]
    fn shoulder_contact_is_not_a_handball_but_a_raised_arm_is() {
        // Balón a la altura del hombro con el brazo natural: toca, no se cobra.
        let shoulder = HandballSituation {
            ball_height: AXILLA_HEIGHT + 0.3,
            arm_extension: 0.25,
            ..Default::default()
        };
        assert!(shoulder.is_shoulder_contact());
        assert!(assess_handball(&shoulder).contact > 0.0);
        assert_eq!(
            handball_decision(&shoulder, 0.0, 0.5),
            HandballDecision::Incidental
        );
        // El mismo balón con el brazo por encima del hombro: antinatural.
        let raised = HandballSituation {
            arm_above_shoulder: true,
            ..shoulder
        };
        assert!(!raised.is_shoulder_contact());
        assert_eq!(
            handball_decision(&raised, 0.0, 0.5),
            HandballDecision::Deliberate
        );
        // Contacto en la axila: se evalúa como mano, no como hombro.
        let axilla = HandballSituation {
            ball_height: AXILLA_HEIGHT,
            arm_extension: 0.25,
            ..Default::default()
        };
        assert!(!axilla.is_shoulder_contact());
        assert!(assess_handball(&axilla).offense > 0.0);
    }

    #[test]
    fn a_self_deflection_on_a_glued_arm_is_not_a_handball() {
        // El balón viene del propio muslo y toca un brazo pegado: no es mano.
        let deflected = HandballSituation {
            deflected_off_self: true,
            arm_extension: 0.1,
            ball_distance: 0.3,
            ..Default::default()
        };
        assert_eq!(assess_handball(&deflected), HandballAssessment::NONE);
        // Con el brazo abierto el cuerpo queda más grande: el desvío no exime.
        let open = HandballSituation {
            arm_extension: 0.9,
            ..deflected
        };
        assert!(assess_handball(&open).offense > 0.7);
        // Brazo abierto de espaldas al balón: igual se cobra por el volumen.
        let turned = HandballSituation {
            arm_extension: 0.9,
            approach_angle: std::f32::consts::PI,
            ..Default::default()
        };
        assert_eq!(
            handball_decision(&turned, 0.0, 0.5),
            HandballDecision::Deliberate
        );
        // Balón a quemarropa: incidental.
        let point_blank = HandballSituation {
            arm_extension: 0.5,
            ball_speed_towards: 30.0,
            ..Default::default()
        };
        assert_ne!(
            handball_decision(&point_blank, 0.0, 0.5),
            HandballDecision::Deliberate
        );
    }

    // -- DOGSO --------------------------------------------------------------

    fn goal() -> Vec2 {
        Vec2::new(105.0, 34.0)
    }

    #[test]
    fn clear_one_on_one_is_an_obvious_goal_chance() {
        let attacker = Vec2::new(85.0, 34.0);
        let heading = (goal() - attacker).normalized_or(Vec2::X);
        let keeper = Some(Vec2::new(103.0, 34.0));
        let score = dogso_score(attacker, heading, goal(), true, keeper, &[]);
        assert!(is_dogso(score), "1 contra el arquero: {score}");
    }

    #[test]
    fn a_covering_defender_takes_the_chance_away() {
        let attacker = Vec2::new(85.0, 34.0);
        let heading = (goal() - attacker).normalized_or(Vec2::X);
        let keeper = Some(Vec2::new(103.0, 34.0));
        let defender = Vec2::new(95.0, 34.0);
        let score = dogso_score(attacker, heading, goal(), true, keeper, &[defender]);
        assert!(!is_dogso(score), "con defensor delante: {score}");
    }

    #[test]
    fn without_control_or_running_away_there_is_no_dogso() {
        let attacker = Vec2::new(85.0, 34.0);
        let heading = (goal() - attacker).normalized_or(Vec2::X);
        let keeper = Some(Vec2::new(103.0, 34.0));
        assert!(!is_dogso(dogso_score(
            attacker, heading, goal(), false, keeper, &[]
        )));
        let away = dogso_score(attacker, -heading, goal(), true, keeper, &[]);
        assert!(!is_dogso(away), "corriendo hacia atrás: {away}");
    }

    #[test]
    fn a_bad_angle_is_less_obvious_than_straight_on() {
        let keeper = Some(Vec2::new(103.0, 34.0));
        let straight = Vec2::new(88.0, 34.0);
        let wide = Vec2::new(88.0, 59.0);
        let aim_s = (goal() - straight).normalized_or(Vec2::X);
        let aim_w = (goal() - wide).normalized_or(Vec2::X);
        let score_straight = dogso_score(straight, aim_s, goal(), true, keeper, &[]);
        let score_wide = dogso_score(wide, aim_w, goal(), true, keeper, &[]);
        assert!(
            score_straight > score_wide,
            "de frente vale más: {score_straight} vs {score_wide}"
        );
    }

    #[test]
    fn far_away_is_not_an_obvious_chance() {
        let attacker = Vec2::new(60.0, 34.0);
        let heading = (goal() - attacker).normalized_or(Vec2::X);
        let score = dogso_score(attacker, heading, goal(), true, None, &[]);
        assert!(!is_dogso(score), "desde 45 m: {score}");
    }

    // -- Juego peligroso ----------------------------------------------------

    #[test]
    fn high_foot_near_a_rival_is_dangerous_play() {
        assert!(high_foot_dangerous(1.8, 0.6, 0.1));
        assert!(!high_foot_dangerous(0.4, 0.6, 0.2), "balón a ras del piso");
        assert!(!high_foot_dangerous(1.8, 3.0, 0.2), "sin rival cerca");
        assert!(!high_foot_dangerous(1.8, 0.6, 0.9), "tirada alta");
    }

    // -- Mano que niega un gol ------------------------------------------------

    #[test]
    fn handball_denying_a_shot_into_the_goal() {
        let goal = Vec2::new(0.0, 34.0);
        // Remate al centro desde 8 m: habría entrado.
        assert!(handball_denies_goal(
            Vec2::new(8.0, 34.0),
            Vec2::new(-20.0, 0.0),
            0.4,
            0.0,
            9.81,
            goal
        ));
        // Desviado al costado: no era gol.
        assert!(!handball_denies_goal(
            Vec2::new(8.0, 34.0),
            Vec2::new(-20.0, 15.0),
            0.4,
            0.0,
            9.81,
            goal
        ));
        // Balón que se aleja del arco: no hay gol negado.
        assert!(!handball_denies_goal(
            Vec2::new(8.0, 34.0),
            Vec2::new(20.0, 0.0),
            0.4,
            0.0,
            9.81,
            goal
        ));
        // Muy lento: no es una ocasión.
        assert!(!handball_denies_goal(
            Vec2::new(8.0, 34.0),
            Vec2::new(-3.0, 0.0),
            0.4,
            0.0,
            9.81,
            goal
        ));
        // Por arriba del travesaño.
        assert!(!handball_denies_goal(
            Vec2::new(8.0, 34.0),
            Vec2::new(-20.0, 0.0),
            3.0,
            2.0,
            9.81,
            goal
        ));
    }
}
