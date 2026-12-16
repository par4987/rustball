//! Geometría de la cancha y helpers compartidos por simulación y render.

use rb_core::math::Vec2;

pub const PITCH_LENGTH: f32 = 105.0;
pub const PITCH_WIDTH: f32 = 68.0;
pub const GOAL_WIDTH: f32 = 7.32;
pub const GOAL_HEIGHT: f32 = 2.44;
pub const PENALTY_AREA_WIDTH: f32 = 40.32;
pub const PENALTY_AREA_DEPTH: f32 = 16.5;
pub const GOAL_AREA_WIDTH: f32 = 18.32;
pub const GOAL_AREA_DEPTH: f32 = 5.5;
pub const PENALTY_SPOT_DISTANCE: f32 = 11.0;
pub const CENTER_CIRCLE_RADIUS: f32 = 9.15;
pub const CORNER_ARC_RADIUS: f32 = 1.0;

pub const CENTER: Vec2 = Vec2::new(PITCH_LENGTH / 2.0, PITCH_WIDTH / 2.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalSide {
    Left,
    Right,
}

impl GoalSide {
    pub fn x(self) -> f32 {
        match self {
            GoalSide::Left => 0.0,
            GoalSide::Right => PITCH_LENGTH,
        }
    }

    pub fn opposite(self) -> GoalSide {
        match self {
            GoalSide::Left => GoalSide::Right,
            GoalSide::Right => GoalSide::Left,
        }
    }
}

pub fn goal_center(side: GoalSide) -> Vec2 {
    Vec2::new(side.x(), PITCH_WIDTH / 2.0)
}

/// Arco que defiende un equipo según su dirección de ataque.
pub fn defending_goal(attacking_dir: f32) -> GoalSide {
    if attacking_dir > 0.0 {
        GoalSide::Left
    } else {
        GoalSide::Right
    }
}

/// Arco al que ataca un equipo.
pub fn attacking_goal(attacking_dir: f32) -> GoalSide {
    defending_goal(attacking_dir).opposite()
}

pub fn goal_mouth_y() -> (f32, f32) {
    (
        PITCH_WIDTH / 2.0 - GOAL_WIDTH / 2.0,
        PITCH_WIDTH / 2.0 + GOAL_WIDTH / 2.0,
    )
}

pub fn in_goal_mouth(y: f32) -> bool {
    let (min, max) = goal_mouth_y();
    (min..=max).contains(&y)
}

pub fn in_penalty_area(p: Vec2, side: GoalSide) -> bool {
    let y_min = PITCH_WIDTH / 2.0 - PENALTY_AREA_WIDTH / 2.0;
    let y_max = PITCH_WIDTH / 2.0 + PENALTY_AREA_WIDTH / 2.0;
    match side {
        GoalSide::Left => p.x >= 0.0 && p.x <= PENALTY_AREA_DEPTH && p.y >= y_min && p.y <= y_max,
        GoalSide::Right => {
            p.x <= PITCH_LENGTH
                && p.x >= PITCH_LENGTH - PENALTY_AREA_DEPTH
                && p.y >= y_min
                && p.y <= y_max
        }
    }
}

pub fn in_goal_area(p: Vec2, side: GoalSide) -> bool {
    let y_min = PITCH_WIDTH / 2.0 - GOAL_AREA_WIDTH / 2.0;
    let y_max = PITCH_WIDTH / 2.0 + GOAL_AREA_WIDTH / 2.0;
    match side {
        GoalSide::Left => p.x >= 0.0 && p.x <= GOAL_AREA_DEPTH && p.y >= y_min && p.y <= y_max,
        GoalSide::Right => {
            p.x <= PITCH_LENGTH
                && p.x >= PITCH_LENGTH - GOAL_AREA_DEPTH
                && p.y >= y_min
                && p.y <= y_max
        }
    }
}

/// Distancia (m) del punto al borde más cercano del área penal de `side`.
///
/// Es positiva adentro del área (cuánto margen queda antes de salir) y
/// negativa afuera (cuánto se pasó).
pub fn penalty_area_margin(p: Vec2, side: GoalSide) -> f32 {
    let y_min = PITCH_WIDTH / 2.0 - PENALTY_AREA_WIDTH / 2.0;
    let y_max = PITCH_WIDTH / 2.0 + PENALTY_AREA_WIDTH / 2.0;
    let (line, other_line) = match side {
        GoalSide::Left => (p.x, PENALTY_AREA_DEPTH - p.x),
        GoalSide::Right => (PITCH_LENGTH - p.x, p.x - (PITCH_LENGTH - PENALTY_AREA_DEPTH)),
    };
    line.min(other_line).min(p.y - y_min).min(y_max - p.y)
}

pub fn penalty_spot(side: GoalSide) -> Vec2 {
    match side {
        GoalSide::Left => Vec2::new(PENALTY_SPOT_DISTANCE, PITCH_WIDTH / 2.0),
        GoalSide::Right => Vec2::new(
            PITCH_LENGTH - PENALTY_SPOT_DISTANCE,
            PITCH_WIDTH / 2.0,
        ),
    }
}

pub fn clamp_to_pitch(p: Vec2) -> Vec2 {
    Vec2::new(
        p.x.clamp(0.0, PITCH_LENGTH),
        p.y.clamp(0.0, PITCH_WIDTH),
    )
}

/// Punto espejado (para posicionar equipos en mitades opuestas).
pub fn mirror(p: Vec2) -> Vec2 {
    Vec2::new(PITCH_LENGTH - p.x, PITCH_WIDTH - p.y)
}

/// Distancia de un punto a un segmento.
pub fn point_segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-6 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Gira `current` hacia `target` como máximo `max_delta` radianes.
///
/// Sirve para que el cuerpo de un jugador no salte de dirección de un paso al
/// otro: el giro es continuo y acotado, como el de una persona.
pub fn rotate_towards(current: Vec2, target: Vec2, max_delta: f32) -> Vec2 {
    let current = current.normalized_or(Vec2::X);
    let target = target.normalized_or(current);
    let a = current.y.atan2(current.x);
    let b = target.y.atan2(target.x);
    let mut diff = b - a;
    while diff > std::f32::consts::PI {
        diff -= std::f32::consts::TAU;
    }
    while diff < -std::f32::consts::PI {
        diff += std::f32::consts::TAU;
    }
    let step = diff.clamp(-max_delta.abs(), max_delta.abs());
    let angle = a + step;
    Vec2::new(angle.cos(), angle.sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn penalty_areas_are_on_both_sides() {
        assert!(in_penalty_area(Vec2::new(10.0, 34.0), GoalSide::Left));
        assert!(in_penalty_area(Vec2::new(95.0, 34.0), GoalSide::Right));
        assert!(!in_penalty_area(CENTER, GoalSide::Left));
        assert!(in_goal_area(Vec2::new(3.0, 34.0), GoalSide::Left));
        assert!(!in_goal_area(Vec2::new(8.0, 34.0), GoalSide::Left));
        // Margen al borde del área: positivo adentro, negativo afuera.
        assert_eq!(penalty_area_margin(Vec2::new(10.0, 34.0), GoalSide::Left), 6.5);
        assert!(penalty_area_margin(Vec2::new(10.0, 5.0), GoalSide::Left) < 0.0);
        assert!(penalty_area_margin(Vec2::new(95.0, 34.0), GoalSide::Right) > 0.0);
    }

    #[test]
    fn goal_sides_depend_on_direction() {
        assert_eq!(defending_goal(1.0), GoalSide::Left);
        assert_eq!(attacking_goal(1.0), GoalSide::Right);
        assert_eq!(defending_goal(-1.0), GoalSide::Right);
        assert_eq!(attacking_goal(-1.0), GoalSide::Left);
    }

    #[test]
    fn mirror_and_clamp() {
        assert_eq!(mirror(Vec2::new(0.0, 0.0)), Vec2::new(105.0, 68.0));
        assert_eq!(clamp_to_pitch(Vec2::new(-5.0, 100.0)), Vec2::new(0.0, 68.0));
    }

    #[test]
    fn segment_distance() {
        let a = Vec2::new(0.0, 0.0);
        let b = Vec2::new(10.0, 0.0);
        assert!((point_segment_distance(Vec2::new(5.0, 3.0), a, b) - 3.0).abs() < 1e-5);
        assert!((point_segment_distance(Vec2::new(-4.0, 0.0), a, b) - 4.0).abs() < 1e-5);
    }

    #[test]
    fn rotate_towards_is_smooth_and_bounded() {
        // Desde +x hacia +y en pasos chicos: nunca supera el giro máximo.
        let mut facing = Vec2::X;
        for _ in 0..30 {
            let next = rotate_towards(facing, Vec2::Y, 0.1);
            let turned = facing.dot(next).clamp(-1.0, 1.0).acos();
            assert!(turned <= 0.1 + 1e-4, "giro de {turned}");
            facing = next;
        }
        assert!((facing - Vec2::Y).length() < 0.05, "debería llegar a +y: {facing:?}");
        // Un giro de 180° tampoco salta: elige un lado y avanza acotado.
        let half = rotate_towards(Vec2::X, -Vec2::X, 0.2);
        assert!((half.length() - 1.0).abs() < 1e-4);
        assert!(half.y.abs() > 0.15, "debe empezar a girar: {half:?}");
    }
}
