//! Árboles de decisión simples de la IA, al estilo de los selectores de PES:
//! cada decisión es una cascada de condiciones resuelta en orden de prioridad
//! (presión, coberturas, arquero, recepción). Son funciones puras: el motor les
//! pasa el estado ya medido y aplica la decisión, así se pueden probar de forma
//! determinista sin simular un partido.

use rb_core::math::Vec2;

/// Qué hace el defensor más cercano al portador rival.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressChoice {
    /// Entrar a robar o anticipar el balón.
    Press,
    /// Contener (jockey): esperar de pie, del lado del arco, sin tirarse.
    Contain,
    /// Reagrupar al puesto: la jugada no justifica comprometerse.
    Recover,
}

/// Decide el papel del que encara al portador rival.
///
/// Orden de prioridad:
/// 1. dentro del área no se entra a la bruta: contener y esperar ayuda;
/// 2. sin cobertura por detrás y con el arco cerca, tirarse regala el mano a
///    mano: contener para retrasar el avance;
/// 3. cansado no se presiona a fondo;
/// 4. lejos de la jugada no se abandona la estructura;
/// 5. con cobertura y presión alta, comprometerse;
/// 6. con dos hombres por detrás se puede arriesgar aunque la presión sea media;
/// 7. encima del portador y sin ayuda, no pasarse de largo;
/// 8. por defecto, presionar si el plan tiene ganas suficientes.
pub fn press_choice(
    distance_to_carrier: f32,
    carrier_to_goal: f32,
    cover_behind: usize,
    in_box: bool,
    pressing: f32,
    stamina: f32,
) -> PressChoice {
    if in_box {
        return PressChoice::Contain;
    }
    if cover_behind == 0 && carrier_to_goal < 32.0 {
        return PressChoice::Contain;
    }
    if stamina < 0.22 {
        return PressChoice::Contain;
    }
    if distance_to_carrier > 22.0 {
        return PressChoice::Recover;
    }
    if cover_behind >= 1 && pressing >= 0.95 {
        return PressChoice::Press;
    }
    if cover_behind >= 2 {
        return PressChoice::Press;
    }
    if distance_to_carrier < 1.6 && cover_behind == 0 {
        return PressChoice::Contain;
    }
    if pressing >= 0.8 {
        PressChoice::Press
    } else {
        PressChoice::Contain
    }
}

/// Qué hace el arquero ante un balón aéreo dentro de su área.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeeperChoice {
    /// Tomarlo con las manos.
    Claim,
    /// Despejarlo de puños.
    Punch,
    /// Quedarse en la línea: no es su balón.
    Stay,
}

/// Decide la salida del arquero a un balón aéreo.
///
/// Una cesión le prohíbe las manos (Ley 12); si el rival llega antes que él, no
/// sale; un balón alto y lejos del cuerpo se despeja de puños en vez de
/// intentar atraparlo.
pub fn keeper_choice(
    ball_height: f32,
    distance_to_ball: f32,
    rival_distance: f32,
    backpass: bool,
) -> KeeperChoice {
    if backpass {
        return KeeperChoice::Stay;
    }
    if rival_distance < distance_to_ball - 0.1 {
        return KeeperChoice::Stay;
    }
    if distance_to_ball > 3.0 {
        return KeeperChoice::Stay;
    }
    if ball_height > 2.2 && distance_to_ball > 1.1 {
        return KeeperChoice::Punch;
    }
    KeeperChoice::Claim
}

/// Con qué parte del cuerpo juega el arquero un balón que no puede tomar con
/// las manos (cesión de un compañero o balón que acaba de soltar, Ley 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeeperBodyControl {
    /// Al piso: se controla con los pies.
    Feet,
    /// Media altura: se baja con el pecho.
    Chest,
    /// Alta y lenta: se cabecea hacia adelante.
    Head,
    /// A altura de manos y demasiado rápida para otra parte: las manos salen
    /// por instinto y se comete la infracción.
    Hands,
    /// Pasa por encima: ni saltando llega.
    Over,
}

/// Decide con qué parte del cuerpo controla el arquero un balón que no puede
/// tomar con las manos.
///
/// `control` es su habilidad de control (0..99: manejo de arquero y control del
/// balón): a mayor control tolera más velocidad con el pecho o la cabeza. La
/// altura manda la parte del cuerpo y la velocidad decide si puede usarla o si
/// las manos reaccionan solas. Un balón muy alto pasa por encima.
pub fn keeper_body_control(height: f32, speed: f32, control: f32) -> KeeperBodyControl {
    let control = control.clamp(0.0, 99.0);
    if height <= 0.9 {
        return KeeperBodyControl::Feet;
    }
    // Tope de velocidad para bajar el balón con el pecho: un balón lento se
    // amortigua; uno fuerte rebota contra el cuerpo.
    let chest_limit = 14.0 + control * 0.10;
    if height <= 1.8 {
        return if speed <= chest_limit {
            KeeperBodyControl::Chest
        } else {
            KeeperBodyControl::Hands
        };
    }
    // A la altura de la cabeza, el margen es menor: cabecear un balón rápido es
    // riesgoso y el arquero levanta las manos.
    let head_limit = 9.0 + control * 0.07;
    if height <= 2.7 {
        return if speed <= head_limit {
            KeeperBodyControl::Head
        } else {
            KeeperBodyControl::Hands
        };
    }
    KeeperBodyControl::Over
}

/// Probabilidad de que el primer toque quede controlado.
///
/// Pesa la técnica del jugador (`ball_control`), si el balón llega por el aire
/// (más difícil de amortiguar), si viene con control cerrado o si el jugador va
/// al encuentro del balón (más fácil), y la presión rival: con un rival encima
/// el control se complica, con espacio se resuelve cómodo.
pub fn first_touch_keep(
    ball_control: u8,
    airborne: bool,
    close_control: bool,
    meeting: bool,
    rival_distance: f32,
) -> f32 {
    let control = ball_control as f32;
    let base = (0.35 + control / 160.0).clamp(0.3, 0.9);
    let pressure = 0.82 + (rival_distance / 9.0).clamp(0.0, 0.33);
    (base
        * if airborne { 0.75 } else { 1.0 }
        * if close_control { 1.5 } else { 1.0 }
        * if meeting { 1.15 } else { 1.0 }
        * pressure)
        .clamp(0.05, 0.95)
}

/// Cómo recibe un pase el jugador que va a controlarlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceptionChoice {
    /// Proteger: el rival está encima, el primer toque va al lado opuesto.
    Shield,
    /// Atacar hacia adelante: hay calle al arco.
    Forward,
    /// Abrir al costado: ni encimado ni con espacio al arco.
    Lateral,
}

/// Decide la orientación del primer toque.
pub fn reception_choice(pressure: f32, space_ahead: f32, toward_goal: bool) -> ReceptionChoice {
    if pressure < 1.2 {
        return ReceptionChoice::Shield;
    }
    if toward_goal && space_ahead > 6.0 {
        return ReceptionChoice::Forward;
    }
    ReceptionChoice::Lateral
}

/// Dirección del primer toque según la decisión.
pub fn reception_direction(
    choice: ReceptionChoice,
    toward_goal: Vec2,
    away_from_rival: Vec2,
    lateral_sign: f32,
) -> Vec2 {
    let toward_goal = toward_goal.normalized_or(Vec2::X);
    match choice {
        ReceptionChoice::Shield => away_from_rival.normalized_or(toward_goal),
        ReceptionChoice::Forward => toward_goal,
        ReceptionChoice::Lateral => {
            let side = toward_goal.perp() * if lateral_sign >= 0.0 { 1.0 } else { -1.0 };
            (side + toward_goal * 0.4).normalized_or(toward_goal)
        }
    }
}

/// Altura del pase elegido: raso o bombeado.
pub use crate::spatial::PassLift;
/// Modo del primer toque: estático o orientado en carrera.
pub use crate::spatial::TouchMode;

/// Decide si un pase sale raso o bombeado mirando la sombra del carril.
///
/// Si el carril está en sombra (`shadow < 0.45`) pero el bloqueador está cerca
/// del pasador (`u < 0.30`), el balón elevado lo supera en el aire: se conmuta a
/// pase bombeado. Un pasador técnico se anima antes al bombeado; uno torpe
/// prefiere el ras aunque el carril esté justo tapado, porque un pase elevado
/// mal golpeado es una pérdida directa.
pub fn pass_style(shadow: f32, blocker_u: Option<f32>, distance: f32, passing: u8) -> PassLift {
    let technique = (passing as f32 / 99.0).clamp(0.0, 1.0);
    let base = crate::spatial::pass_lift(shadow, blocker_u, distance);
    let near_blocker = blocker_u.map(|u| u < 0.30).unwrap_or(false);
    if base == PassLift::Ground
        && near_blocker
        && shadow < 0.45 + technique * 0.10
        && distance <= 32.0
    {
        return PassLift::Lob;
    }
    base
}

/// Modo de primer toque según la velocidad del jugador: en carrera el toque
/// orienta, parado amortigua. La técnica del jugador no cambia el modo, sólo la
/// calidad del toque (ver [`crate::spatial::first_touch`]).
pub fn first_touch_mode(speed: f32) -> TouchMode {
    crate::spatial::touch_mode_for_speed(speed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_the_box_the_defender_contains() {
        assert_eq!(
            press_choice(1.0, 8.0, 3, true, 1.3, 0.9),
            PressChoice::Contain
        );
    }

    #[test]
    fn without_cover_near_own_goal_the_defender_delays() {
        assert_eq!(
            press_choice(5.0, 25.0, 0, false, 1.3, 0.9),
            PressChoice::Contain
        );
        // Con un compañero cubriendo, ya puede comprometerse.
        assert_eq!(
            press_choice(5.0, 25.0, 1, false, 1.3, 0.9),
            PressChoice::Press
        );
    }

    #[test]
    fn high_pressing_with_cover_commits() {
        assert_eq!(
            press_choice(8.0, 50.0, 1, false, 1.1, 0.9),
            PressChoice::Press
        );
        // Presión baja: sostiene.
        assert_eq!(
            press_choice(8.0, 50.0, 1, false, 0.75, 0.9),
            PressChoice::Contain
        );
    }

    #[test]
    fn tired_or_far_away_players_do_not_dive_in() {
        assert_eq!(
            press_choice(4.0, 50.0, 2, false, 1.3, 0.1),
            PressChoice::Contain
        );
        assert_eq!(
            press_choice(30.0, 50.0, 2, false, 1.3, 0.9),
            PressChoice::Recover
        );
    }

    #[test]
    fn a_keeper_stays_for_a_backpass_or_a_rival_that_arrives_first() {
        assert_eq!(keeper_choice(1.8, 1.0, 4.0, true), KeeperChoice::Stay);
        assert_eq!(keeper_choice(1.8, 2.0, 1.0, false), KeeperChoice::Stay);
        assert_eq!(keeper_choice(1.8, 1.0, 4.0, false), KeeperChoice::Claim);
        // Balón alto y lejos del cuerpo: mejor puñetazo que manotear.
        assert_eq!(keeper_choice(2.6, 2.0, 5.0, false), KeeperChoice::Punch);
    }

    #[test]
    fn reception_decision_orders_shield_forward_lateral() {
        // Rival encima: primero proteger.
        assert_eq!(reception_choice(0.6, 20.0, true), ReceptionChoice::Shield);
        // Con espacio y mirando al arco: atacar.
        assert_eq!(reception_choice(4.0, 12.0, true), ReceptionChoice::Forward);
        // Sin calle al arco: abrir al costado.
        assert_eq!(reception_choice(4.0, 2.0, true), ReceptionChoice::Lateral);
        let dir = reception_direction(ReceptionChoice::Forward, Vec2::X, -Vec2::Y, 1.0);
        assert!(dir.x > 0.9);
    }

    #[test]
    fn a_keeper_uses_his_body_on_a_backpass_and_never_the_hands_for_free() {
        // Raso: pies.
        assert_eq!(keeper_body_control(0.2, 20.0, 70.0), KeeperBodyControl::Feet);
        // Media altura y lento: pecho, no manos.
        assert_eq!(keeper_body_control(1.3, 6.0, 70.0), KeeperBodyControl::Chest);
        // Alta y lenta: cabezazo.
        assert_eq!(keeper_body_control(2.0, 5.0, 70.0), KeeperBodyControl::Head);
        // A altura de manos y rápido: las manos reaccionan (infracción).
        assert_eq!(keeper_body_control(1.3, 28.0, 70.0), KeeperBodyControl::Hands);
        assert_eq!(keeper_body_control(2.0, 24.0, 70.0), KeeperBodyControl::Hands);
        // Muy alto: pasa por encima.
        assert_eq!(keeper_body_control(2.8, 5.0, 70.0), KeeperBodyControl::Over);
    }

    #[test]
    fn more_control_tolerates_faster_balls_with_the_chest() {
        let speed = 20.0;
        let clumsy = keeper_body_control(1.4, speed, 20.0);
        let skilled = keeper_body_control(1.4, speed, 95.0);
        assert_eq!(clumsy, KeeperBodyControl::Hands);
        assert_eq!(skilled, KeeperBodyControl::Chest);
    }

    #[test]
    fn the_first_touch_improves_with_technique_and_space() {        let base = first_touch_keep(60, false, false, false, 5.0);
        assert!(first_touch_keep(90, false, false, false, 5.0) > base, "más técnica");
        assert!(first_touch_keep(60, true, false, false, 5.0) < base, "por el aire");
        assert!(first_touch_keep(60, false, true, false, 5.0) > base, "control cerrado");
        assert!(first_touch_keep(60, false, false, true, 5.0) > base, "va al encuentro");
        assert!(first_touch_keep(60, false, false, false, 0.5) < base, "rival encima");
        assert!(
            first_touch_keep(60, false, false, false, 12.0) > first_touch_keep(60, false, false, false, 0.5),
            "con espacio se controla mejor que con un rival encima"
        );
        // Nunca es una certeza ni un imposible.
        assert!(first_touch_keep(99, false, true, true, 30.0) <= 0.95);
        assert!(first_touch_keep(1, true, false, false, 0.0) >= 0.05);
    }

    #[test]
    fn a_shadowed_lane_with_a_near_blocker_switches_to_a_lob() {
        // Sombra baja y bloqueador pegado al pasador: bombeado.
        assert_eq!(pass_style(0.2, Some(0.15), 18.0, 70), PassLift::Lob);
        // El mismo carril tapado pero con el bloqueador cerca del receptor: no.
        assert_eq!(pass_style(0.2, Some(0.75), 18.0, 70), PassLift::Ground);
        // Carril limpio: raso.
        assert_eq!(pass_style(0.92, Some(0.15), 18.0, 70), PassLift::Ground);
        // Largo: ya vuela.
        assert_eq!(pass_style(0.92, None, 40.0, 50), PassLift::Lob);
        // Un pasador técnico conmuta con una sombra algo mejor que uno torpe.
        let technique = pass_style(0.51, Some(0.2), 18.0, 95);
        let clumsy = pass_style(0.51, Some(0.2), 18.0, 10);
        assert_eq!(technique, PassLift::Lob);
        assert_eq!(clumsy, PassLift::Ground);
    }

    #[test]
    fn touch_mode_follows_the_running_speed() {
        assert_eq!(first_touch_mode(0.0), TouchMode::Static);
        assert_eq!(first_touch_mode(1.5), TouchMode::Static);
        assert_eq!(first_touch_mode(6.0), TouchMode::OrientedRun);
    }
}
