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
}
