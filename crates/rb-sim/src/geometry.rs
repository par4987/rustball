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
}
