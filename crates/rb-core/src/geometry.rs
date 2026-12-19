//! Geometría de la cancha y helpers compartidos por simulación y render.
//!
//! Las constantes de este módulo son la cancha reglamentaria de 11v11. Para
//! formatos reducidos (fútbol 4v4, 5v5, ...) [`PitchGeometry`] guarda las mismas
//! medidas escaladas de forma uniforme y el motor de partido la consulta en vez
//! de las constantes: el 11v11 usa [`PitchGeometry::STANDARD`], idéntico a las
//! constantes de siempre.
//!
//! Vive en `rb-core` porque la usan las dos puntas del juego: la simulación
//! (`rb-sim`, reexportada como `rb_sim::geometry`) y la presentación
//! (`rb-render`, que sólo depende de este crate). Así las medidas
//! reglamentarias están definidas una sola vez y la cancha efectiva de un
//! partido viaja como dato (`PitchGeometry`) hasta la cámara, el radar y el HUD.

use crate::math::Vec2;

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

/// Medidas de la cancha para un partido.
///
/// Todos los campos son metros. [`PitchGeometry::STANDARD`] repite las
/// constantes reglamentarias del módulo, así que un partido 11v11 se comporta
/// exactamente igual que antes de existir este tipo. Un formato reducido usa
/// [`PitchGeometry::for_players`], que escala el campo (y sus áreas) de forma
/// uniforme conservando la superficie por jugador.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchGeometry {
    pub length: f32,
    pub width: f32,
    pub goal_width: f32,
    pub goal_height: f32,
    pub penalty_area_width: f32,
    pub penalty_area_depth: f32,
    pub goal_area_width: f32,
    pub goal_area_depth: f32,
    pub penalty_spot_distance: f32,
    pub center_circle_radius: f32,
    pub corner_arc_radius: f32,
}

impl PitchGeometry {
    /// Cancha reglamentaria (105 x 68 m): el default de todo partido 11v11.
    pub const STANDARD: PitchGeometry = PitchGeometry {
        length: PITCH_LENGTH,
        width: PITCH_WIDTH,
        goal_width: GOAL_WIDTH,
        goal_height: GOAL_HEIGHT,
        penalty_area_width: PENALTY_AREA_WIDTH,
        penalty_area_depth: PENALTY_AREA_DEPTH,
        goal_area_width: GOAL_AREA_WIDTH,
        goal_area_depth: GOAL_AREA_DEPTH,
        penalty_spot_distance: PENALTY_SPOT_DISTANCE,
        center_circle_radius: CENTER_CIRCLE_RADIUS,
        corner_arc_radius: CORNER_ARC_RADIUS,
    };

    /// Cancha escalada de forma uniforme: `scale` 1.0 es la reglamentaria.
    /// El arco conserva su altura reglamentaria (un arco de 4v4 no puede ser
    /// altísimo) pero achica su ancho con el campo.
    pub fn scaled(scale: f32) -> Self {
        if !scale.is_finite() || scale >= 1.0 {
            return Self::STANDARD;
        }
        let scale = scale.clamp(0.25, 1.0);
        let mut pitch = Self::STANDARD;
        pitch.length = PITCH_LENGTH * scale;
        pitch.width = PITCH_WIDTH * scale;
        pitch.goal_width = (GOAL_WIDTH * scale).max(2.4);
        pitch.penalty_area_width = PENALTY_AREA_WIDTH * scale;
        pitch.penalty_area_depth = PENALTY_AREA_DEPTH * scale;
        pitch.goal_area_width = GOAL_AREA_WIDTH * scale;
        pitch.goal_area_depth = GOAL_AREA_DEPTH * scale;
        pitch.penalty_spot_distance = PENALTY_SPOT_DISTANCE * scale;
        pitch.center_circle_radius = CENTER_CIRCLE_RADIUS * scale;
        pitch.corner_arc_radius = (CORNER_ARC_RADIUS * scale).max(0.5);
        pitch
    }

    /// Cancha para `per_side` jugadores por equipo.
    ///
    /// La escala es `sqrt(per_side / 11)`: la superficie por jugador queda
    /// igual que en 11v11 (8 jugadores en 4v4 ocupan un 36% del área de 22 en
    /// 11v11). Con 11 o más jugadores es la cancha reglamentaria.
    pub fn for_players(per_side: usize) -> Self {
        if per_side >= 11 {
            return Self::STANDARD;
        }
        let scale = (per_side.clamp(1, 11) as f32 / 11.0).sqrt();
        Self::scaled(scale)
    }

    /// Factor de escala respecto de la cancha reglamentaria (1.0 en 11v11).
    pub fn scale(&self) -> f32 {
        if PITCH_LENGTH > 0.0 {
            self.length / PITCH_LENGTH
        } else {
            1.0
        }
    }

    pub fn center(&self) -> Vec2 {
        Vec2::new(self.length / 2.0, self.width / 2.0)
    }

    /// x de la línea de gol de `side`.
    pub fn goal_x(&self, side: GoalSide) -> f32 {
        match side {
            GoalSide::Left => 0.0,
            GoalSide::Right => self.length,
        }
    }

    pub fn goal_center(&self, side: GoalSide) -> Vec2 {
        Vec2::new(self.goal_x(side), self.width / 2.0)
    }

    pub fn goal_mouth_y(&self) -> (f32, f32) {
        (
            self.width / 2.0 - self.goal_width / 2.0,
            self.width / 2.0 + self.goal_width / 2.0,
        )
    }

    pub fn in_goal_mouth(&self, y: f32) -> bool {
        let (min, max) = self.goal_mouth_y();
        (min..=max).contains(&y)
    }

    pub fn in_penalty_area(&self, p: Vec2, side: GoalSide) -> bool {
        let y_min = self.width / 2.0 - self.penalty_area_width / 2.0;
        let y_max = self.width / 2.0 + self.penalty_area_width / 2.0;
        match side {
            GoalSide::Left => {
                p.x >= 0.0 && p.x <= self.penalty_area_depth && p.y >= y_min && p.y <= y_max
            }
            GoalSide::Right => {
                p.x <= self.length
                    && p.x >= self.length - self.penalty_area_depth
                    && p.y >= y_min
                    && p.y <= y_max
            }
        }
    }

    pub fn in_goal_area(&self, p: Vec2, side: GoalSide) -> bool {
        let y_min = self.width / 2.0 - self.goal_area_width / 2.0;
        let y_max = self.width / 2.0 + self.goal_area_width / 2.0;
        match side {
            GoalSide::Left => {
                p.x >= 0.0 && p.x <= self.goal_area_depth && p.y >= y_min && p.y <= y_max
            }
            GoalSide::Right => {
                p.x <= self.length
                    && p.x >= self.length - self.goal_area_depth
                    && p.y >= y_min
                    && p.y <= y_max
            }
        }
    }

    /// Distancia (m) al borde más cercano del área penal de `side`: positiva
    /// adentro, negativa afuera.
    pub fn penalty_area_margin(&self, p: Vec2, side: GoalSide) -> f32 {
        let y_min = self.width / 2.0 - self.penalty_area_width / 2.0;
        let y_max = self.width / 2.0 + self.penalty_area_width / 2.0;
        let (line, other_line) = match side {
            GoalSide::Left => (p.x, self.penalty_area_depth - p.x),
            GoalSide::Right => (
                self.length - p.x,
                p.x - (self.length - self.penalty_area_depth),
            ),
        };
        line.min(other_line).min(p.y - y_min).min(y_max - p.y)
    }

    pub fn penalty_spot(&self, side: GoalSide) -> Vec2 {
        match side {
            GoalSide::Left => Vec2::new(self.penalty_spot_distance, self.width / 2.0),
            GoalSide::Right => {
                Vec2::new(self.length - self.penalty_spot_distance, self.width / 2.0)
            }
        }
    }

    pub fn clamp_to_pitch(&self, p: Vec2) -> Vec2 {
        Vec2::new(p.x.clamp(0.0, self.length), p.y.clamp(0.0, self.width))
    }

    pub fn mirror(&self, p: Vec2) -> Vec2 {
        Vec2::new(self.length - p.x, self.width - p.y)
    }

    /// ¿El punto está dentro de la cancha (con tolerancia)?
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= 0.0 && p.x <= self.length && p.y >= 0.0 && p.y <= self.width
    }
}

impl Default for PitchGeometry {
    fn default() -> Self {
        Self::STANDARD
    }
}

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

    #[test]
    fn standard_geometry_matches_the_regulation_constants() {
        let pitch = PitchGeometry::STANDARD;
        assert_eq!(pitch, PitchGeometry::default());
        assert_eq!(pitch.length, PITCH_LENGTH);
        assert_eq!(pitch.width, PITCH_WIDTH);
        assert_eq!(pitch.center(), CENTER);
        assert_eq!(pitch.goal_center(GoalSide::Right), Vec2::new(105.0, 34.0));
        assert_eq!(pitch.goal_mouth_y(), goal_mouth_y());
        assert_eq!(pitch.penalty_spot(GoalSide::Left), penalty_spot(GoalSide::Left));
        assert_eq!(
            pitch.clamp_to_pitch(Vec2::new(-3.0, 80.0)),
            clamp_to_pitch(Vec2::new(-3.0, 80.0))
        );
        assert_eq!(pitch.scale(), 1.0);
        assert!(pitch.in_penalty_area(Vec2::new(10.0, 34.0), GoalSide::Left));
        assert!(!pitch.in_penalty_area(CENTER, GoalSide::Left));
    }

    #[test]
    fn small_pitch_scales_areas_and_keeps_everything_inside() {
        let small = PitchGeometry::for_players(4);
        assert!(small.length < PITCH_LENGTH);
        assert!(small.width < PITCH_WIDTH);
        assert!(small.goal_width < GOAL_WIDTH);
        // Misma superficie por jugador: 8 jugadores en la cancha reducida.
        let area_ratio = (small.length * small.width) / (PITCH_LENGTH * PITCH_WIDTH);
        assert!((area_ratio - 4.0 / 11.0).abs() < 1e-3, "área relativa {area_ratio}");
        // El área penal escalada sigue adentro de la cancha y el punto penal
        // también.
        let spot = small.penalty_spot(GoalSide::Left);
        assert!(small.in_penalty_area(spot, GoalSide::Left));
        assert!(!small.in_penalty_area(small.center(), GoalSide::Left));
        assert_eq!(
            small.clamp_to_pitch(Vec2::new(-1.0, small.width + 1.0)),
            Vec2::new(0.0, small.width)
        );
        assert!(small.in_goal_area(Vec2::new(1.0, small.width / 2.0), GoalSide::Left));
        // El arco conserva la altura reglamentaria.
        assert_eq!(small.goal_height, GOAL_HEIGHT);
        // Y el 11v11 sigue siendo el reglamentario.
        assert_eq!(PitchGeometry::for_players(11), PitchGeometry::STANDARD);
        assert_eq!(PitchGeometry::for_players(22), PitchGeometry::STANDARD);
    }
}
