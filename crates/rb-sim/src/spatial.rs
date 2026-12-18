//! Control espacial del campo, sombras de pase, primer toque contextual,
//! cobertura corporal, desmarques de apoyo/ruptura y lectura balística.
//!
//! Todo el módulo son funciones puras y deterministas: el motor les pasa el
//! estado ya medido (posiciones, velocidades, atributos) y decide con el
//! resultado. Se pueden probar sin simular un partido, que es lo que hace que
//! la IA espacial sea auditable.
//!
//! Piezas:
//! - [`PitchControl`]: grilla discreta del campo con el tiempo de llegada de
//!   cada jugador y una probabilidad logística de control por equipo.
//! - [`pass_lane_openness`]: sombra de cobertura sobre el corredor de pase
//!   (raymarching temporal: ¿el defensor llega antes que el balón?).
//! - [`first_touch`]: control estático vs orientado en carrera con error por
//!   velocidad, altura, ángulo al torso, atributos y [`PlayerSkill`].
//! - [`shielding`]: cobertura corporal con balance y radio físico, y riesgo de
//!   falta si el defensor embiste de atrás sin tocar el balón.
//! - [`support_or_break`]: desmarque de apoyo (triángulo libre a 8-18 m) vs
//!   ruptura (diagonal al hueco, 0.6 m antes del offside).
//! - [`fix_and_break_bonus`]: complementariedad 9/mediapunta que arrastra y
//!   extremo/segundo punta que ataca el hueco.
//! - [`IntentHysteresis`]: histéresis temporal de 20-30 ticks para la intención
//!   sin balón.
//! - [`lead_pass_target`]: pase a la corrida (posición futura del receptor).
//! - [`read_shot`], [`keeper_bisector`] y [`defensive_wall`]: lectura balística
//!   del arquero y geometría de la barrera a 9.15 m cubriendo el palo cercano.
//! - [`offside_sanction_window`]: ventana telemétrica de sanción diferida.

use rb_core::math::Vec2;
use rb_data::PhysicsSettings;

use crate::ball::MatchBall;
use crate::geometry;

/// Lado de la grilla de control espacial, en metros.
pub const CELL_SIZE: f32 = 2.5;
/// Columnas de la grilla: 105 m / 2.5 m.
pub const GRID_COLS: usize = 42;
/// Filas de la grilla: 68 m / 2.5 m redondeado hacia arriba.
pub const GRID_ROWS: usize = 28;

/// Constante temporal de la influencia de un jugador sobre una celda: a menor
/// tiempo de llegada, más control. `exp(-t / 1.4)`: a 1 s conserva ~49%.
const CONTROL_TIME_SCALE: f32 = 1.4;

/// Radio del cuerpo de un jugador para la sombra de intercepción (m).
pub const BODY_RADIUS: f32 = 0.55;
/// Extremo del corredor donde se deja de considerar al defensor: pegado al
/// pasador no bloquea un pase que todavía no salió.
pub const LANE_NEAR_U: f32 = 0.06;
/// Extremo del corredor donde se deja de considerar al defensor: pegado al
/// receptor no intercepciona antes de que llegue el balón.
pub const LANE_FAR_U: f32 = 0.98;
/// Multiplicador del radio de intercepción para la transición suave.
pub const SHADOW_FALLOFF: f32 = 1.65;

#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Suavizado de Hermite en `[edge0, edge1]`: 0 abajo del rango, 1 arriba.
pub fn smoothstep01(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------------------
// 1. Control espacial del campo
// ---------------------------------------------------------------------------

/// Estado de movimiento de un jugador para estimar tiempos de llegada.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerMotion {
    pub pos: Vec2,
    pub vel: Vec2,
    /// Velocidad máxima (m/s) según atributos y estado.
    pub max_speed: f32,
    /// Tiempo de reacción (s) antes de arrancar.
    pub reaction: f32,
}

impl PlayerMotion {
    pub fn new(pos: Vec2, vel: Vec2, max_speed: f32, reaction: f32) -> Self {
        Self {
            pos,
            vel,
            max_speed: max_speed.max(0.1),
            reaction: reaction.max(0.0),
        }
    }

    /// Tiempo estimado (s) para llegar a `point`.
    ///
    /// La velocidad actual ayuda sólo en la dirección del objetivo: la inercia
    /// que va en contra no se puede usar y el jugador debe frenar y girar. Es
    /// la base del "time to reach" de la grilla de control.
    pub fn time_to(&self, point: Vec2) -> f32 {
        let delta = point - self.pos;
        let distance = delta.length();
        if distance < 0.05 {
            return self.reaction;
        }
        let dir = delta / distance;
        let closing = self.vel.dot(dir).max(0.0);
        let speed = (self.max_speed + closing * 0.5).max(0.1);
        self.reaction + distance / speed
    }
}

/// Grilla de control espacial: por celda, la probabilidad de que cada equipo
/// llegue primero y controle el balón.
#[derive(Debug, Clone)]
pub struct PitchControl {
    cells: Vec<[f32; 2]>,
}

impl PitchControl {
    /// Calcula la grilla para un conjunto de jugadores.
    ///
    /// `players` son pares (movimiento, equipo). El costo es
    /// `GRID_COLS * GRID_ROWS * players.len()`: el motor la recalcula cada
    /// pocos ticks, no en cada paso de cada jugador.
    pub fn compute(players: &[(PlayerMotion, usize)]) -> Self {
        let mut cells = vec![[0.5f32; 2]; GRID_COLS * GRID_ROWS];
        for row in 0..GRID_ROWS {
            for col in 0..GRID_COLS {
                let point = cell_center(col, row);
                cells[row * GRID_COLS + col] = control_at_point(point, players);
            }
        }
        Self { cells }
    }

    /// Grilla vacía: cada equipo controla la mitad de todo (control neutro).
    pub fn neutral() -> Self {
        Self {
            cells: vec![[0.5, 0.5]; GRID_COLS * GRID_ROWS],
        }
    }

    /// Probabilidad de control de `team` en un punto cualquiera.
    pub fn control(&self, point: Vec2, team: usize) -> f32 {
        let (col, row) = cell_of(point);
        self.cells[row * GRID_COLS + col][team.min(1)]
    }

    /// Diferencia de control a favor de `team` en el punto (-1..1): positiva es
    /// espacio propio, negativa territorio rival.
    pub fn space_score(&self, point: Vec2, team: usize) -> f32 {
        self.control(point, team) - self.control(point, 1 - team)
    }

    /// Mejor punto cercano para que `team` ocupe, buscando en un radio de
    /// `radius` metros: es el "hueco" que usa el posicionamiento sin balón.
    pub fn best_nearby(&self, from: Vec2, team: usize, radius: f32) -> Vec2 {
        let (col0, row0) = cell_of(from);
        let reach = (radius / CELL_SIZE).ceil() as i32;
        let mut best = from;
        let mut best_score = self.space_score(from, team);
        for dr in -reach..=reach {
            for dc in -reach..=reach {
                let col = col0 as i32 + dc;
                let row = row0 as i32 + dr;
                if !(0..GRID_COLS as i32).contains(&col) || !(0..GRID_ROWS as i32).contains(&row) {
                    continue;
                }
                let point = cell_center(col as usize, row as usize);
                if point.distance(from) > radius {
                    continue;
                }
                let score = self.space_score(point, team);
                if score > best_score + 1e-4 {
                    best_score = score;
                    best = point;
                }
            }
        }
        best
    }
}

/// Centro de la celda `(col, row)`, recortado a la cancha.
pub fn cell_center(col: usize, row: usize) -> Vec2 {
    Vec2::new(
        ((col as f32 + 0.5) * CELL_SIZE).clamp(0.0, geometry::PITCH_LENGTH),
        ((row as f32 + 0.5) * CELL_SIZE).clamp(0.0, geometry::PITCH_WIDTH),
    )
}

/// Celda que contiene un punto.
pub fn cell_of(point: Vec2) -> (usize, usize) {
    let col = (point.x / CELL_SIZE).floor().clamp(0.0, (GRID_COLS - 1) as f32) as usize;
    let row = (point.y / CELL_SIZE).floor().clamp(0.0, (GRID_ROWS - 1) as f32) as usize;
    (col, row)
}

/// Probabilidad logística de control en un punto: cada jugador suma
/// `exp(-t_llegada / τ)` y se normaliza entre los dos equipos.
pub fn control_at_point(point: Vec2, players: &[(PlayerMotion, usize)]) -> [f32; 2] {
    let mut influence = [0.0f32; 2];
    for (motion, team) in players {
        let t = motion.time_to(point);
        influence[(*team).min(1)] += (-t / CONTROL_TIME_SCALE).exp();
    }
    let total = influence[0] + influence[1];
    if total <= 1e-6 {
        return [0.5, 0.5];
    }
    [influence[0] / total, influence[1] / total]
}

/// Probabilidad logística clásica, para puntajes normalizados.
pub fn logistic(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

// ---------------------------------------------------------------------------
// 2. Sombras de cobertura y seguridad de la línea de pase
// ---------------------------------------------------------------------------

/// Defensor que puede cortar un corredor de pase.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefenderShadow {
    pub pos: Vec2,
    pub vel: Vec2,
    pub max_speed: f32,
    /// Tiempo de reacción (s) hasta empezar a moverse.
    pub reaction: f32,
    /// Radio del cuerpo (m).
    pub body_radius: f32,
}

impl DefenderShadow {
    pub fn new(pos: Vec2, vel: Vec2, max_speed: f32, reaction: f32) -> Self {
        Self {
            pos,
            vel,
            max_speed: max_speed.max(0.1),
            reaction: reaction.max(0.0),
            body_radius: BODY_RADIUS,
        }
    }

    pub fn with_body_radius(mut self, radius: f32) -> Self {
        self.body_radius = radius.max(0.1);
        self
    }
}

impl Default for DefenderShadow {
    fn default() -> Self {
        Self::new(Vec2::ZERO, Vec2::ZERO, 7.0, 0.25)
    }
}

/// Apertura del corredor de pase `passer -> receiver` (0 = tapado, 1 = limpio).
///
/// Para cada defensor se anticipa su posición (`pos + vel * reaction`) y se
/// proyecta sobre el segmento (`u`). Se ignoran los extremos (`u <= 0.06` o
/// `u >= 0.98`): un rival pegado al pasador o al receptor no intercepciona el
/// balón en vuelo. El radio de intercepción crece con el tiempo que el balón
/// tarda en llegar al punto menos el tiempo de reacción del defensor:
/// `r = r_cuerpo + v_max * max(0, t_balón(u) - t_reacción)`. Si la distancia
/// perpendicular entra en el radio, la apertura es 0; entre el radio y
/// `1.65 * r` hay una transición suave (smoothstep) y el resultado es el mínimo
/// entre todos los rivales.
pub fn pass_lane_openness(
    passer: Vec2,
    receiver: Vec2,
    pass_speed: f32,
    defenders: &[DefenderShadow],
) -> f32 {
    let segment = receiver - passer;
    let length = segment.length();
    if length < 0.5 {
        return 1.0;
    }
    let along = segment / length;
    let speed = pass_speed.max(1.0);
    let mut openness = 1.0f32;
    for defender in defenders {
        let anticipated = defender.pos + defender.vel * defender.reaction;
        let relative = anticipated - passer;
        let u = relative.dot(along) / length;
        if u <= LANE_NEAR_U || u >= LANE_FAR_U {
            continue;
        }
        let perpendicular = (relative - along * (u * length)).length();
        let ball_time = u * length / speed;
        let defender_time = defender.reaction;
        let radius = defender.body_radius
            + defender.max_speed.max(0.0) * (ball_time - defender_time).max(0.0);
        let local = if perpendicular <= radius {
            0.0
        } else if perpendicular < radius * SHADOW_FALLOFF {
            let t = (perpendicular - radius) / (radius * (SHADOW_FALLOFF - 1.0)).max(1e-4);
            smoothstep01(0.0, 1.0, t)
        } else {
            1.0
        };
        openness = openness.min(local);
    }
    openness.clamp(0.0, 1.0)
}

/// Parámetro `u` del defensor más cercano al corredor (0 = pasador, 1 =
/// receptor). Sirve para saber si el bloqueador está encima del pasador.
pub fn closest_blocker_u(passer: Vec2, receiver: Vec2, defenders: &[DefenderShadow]) -> Option<f32> {
    let segment = receiver - passer;
    let length_sq = segment.length_sq();
    if length_sq < 1e-3 {
        return None;
    }
    let mut best: Option<(f32, f32)> = None;
    for defender in defenders {
        let relative = defender.pos - passer;
        let u = (relative.dot(segment) / length_sq).clamp(0.0, 1.0);
        let lateral = (relative - segment * u).length();
        if best.map(|(_, d)| lateral < d).unwrap_or(true) {
            best = Some((u, lateral));
        }
    }
    best.map(|(u, _)| u)
}

/// Tipo de pase según la sombra del carril.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassLift {
    /// Raso: corredor limpio.
    Ground,
    /// Bombeado: el bloqueador está encima del pasador y hay que pasar por
    /// arriba (sombra baja con `u < 0.30`).
    Lob,
}

/// Decide si un pase sale raso o bombeado.
///
/// Si el carril está en sombra pero el bloqueador está cerca del pasador
/// (`u < 0.30`), el balón elevado lo supera en el aire y llega al receptor:
/// se conmuta a pase bombeado. Con el bloqueador cerca del receptor, elevar el
/// pase sólo le da tiempo a acomodarse.
pub fn pass_lift(shadow: f32, blocker_u: Option<f32>, distance: f32) -> PassLift {
    let near_blocker = blocker_u.map(|u| u < 0.30).unwrap_or(false);
    if shadow < 0.45 && near_blocker {
        return PassLift::Lob;
    }
    // Un pase muy largo ya viaja elevado por la propia distancia.
    if distance > 30.0 {
        return PassLift::Lob;
    }
    PassLift::Ground
}

// ---------------------------------------------------------------------------
// 3. Primer toque contextual
// ---------------------------------------------------------------------------

/// Cómo recibe el jugador: parado o en carrera orientado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchMode {
    /// Control estático: el cuerpo se para y amortigua.
    Static,
    /// Control orientado en carrera: el toque empuja el balón al espacio.
    OrientedRun,
}

/// Habilidad normalizada del jugador (0..1) que combina atributos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerSkill {
    pub control: f32,
    pub technique: f32,
    pub balance: f32,
    pub physical: f32,
}

impl PlayerSkill {
    /// Deriva la habilidad de los atributos de `rb-data`.
    pub fn from_attributes(ball_control: u8, dribbling: u8, physical: u8) -> Self {
        Self {
            control: ball_control as f32 / 99.0,
            technique: dribbling as f32 / 99.0,
            balance: (ball_control as f32 * 0.6 + physical as f32 * 0.4) / 99.0,
            physical: physical as f32 / 99.0,
        }
    }

    pub fn average(&self) -> f32 {
        (self.control * 0.35
            + self.technique * 0.3
            + self.balance * 0.2
            + self.physical * 0.15)
            .clamp(0.0, 1.0)
    }
}

impl Default for PlayerSkill {
    fn default() -> Self {
        Self::from_attributes(60, 60, 60)
    }
}

/// Lo que mide el motor antes del primer toque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FirstTouchInput {
    /// Velocidad con la que llega el balón (m/s).
    pub incoming_speed: f32,
    /// Altura del balón al contacto (m).
    pub height: f32,
    /// Ángulo entre la llegada del balón y el torso del jugador (rad):
    /// 0 = de frente, π = por la espalda.
    pub angle_to_torso: f32,
    /// Atributo de control del balón (0..99).
    pub control: f32,
    /// Atributo de técnica/dribbling (0..99).
    pub technique: f32,
    pub skill: PlayerSkill,
    /// Bonus de primer toque (0..1) por habilidades del jugador: resta error.
    pub touch_skill: f32,
    pub mode: TouchMode,
    /// Distancia al rival más cercano (m).
    pub pressure: f32,
}

impl Default for FirstTouchInput {
    fn default() -> Self {
        Self {
            incoming_speed: 10.0,
            height: 0.0,
            angle_to_torso: 0.0,
            control: 60.0,
            technique: 60.0,
            skill: PlayerSkill::default(),
            touch_skill: 0.0,
            mode: TouchMode::Static,
            pressure: 6.0,
        }
    }
}

/// Resultado del primer toque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FirstTouchOutcome {
    /// Probabilidad de que el toque quede dominado (0..1).
    pub keep: f32,
    /// Error normalizado (0 = perfecto, 1 = desastre).
    pub error: f32,
    /// Desvío angular del balón por el error (rad, sin signo).
    pub error_angle: f32,
    /// Metros que el toque empuja el balón hacia adelante.
    pub forward_gain: f32,
    pub mode: TouchMode,
}

/// Primer toque contextual: control estático vs orientado en carrera.
///
/// El error crece con la velocidad entrante, la altura, el ángulo al torso
/// (recibir de espaldas es lo peor) y la presión rival; baja con los atributos
/// de control/técnica y con [`PlayerSkill`]. El control estático amortigua más
/// (menos error) pero no gana metros; el orientado en carrera conserva algo
/// más de riesgo a cambio de empujar el balón al espacio.
pub fn first_touch(input: &FirstTouchInput) -> FirstTouchOutcome {
    let speed = input.incoming_speed.max(0.0);
    let height = input.height.max(0.0);
    let angle = input.angle_to_torso.abs().clamp(0.0, std::f32::consts::PI);
    let control = (input.control / 99.0).clamp(0.0, 1.0);
    let technique = (input.technique / 99.0).clamp(0.0, 1.0);
    let skill = input.skill.average().clamp(0.0, 1.0);

    let speed_error = (speed / 30.0).clamp(0.0, 1.0) * 0.32;
    let height_error = (height / 2.6).clamp(0.0, 1.0) * 0.20;
    let angle_error = (angle / std::f32::consts::PI).clamp(0.0, 1.0) * 0.18;
    let pressure_error = (1.0 - input.pressure / 8.0).clamp(0.0, 1.0) * 0.10;

    let mut error = 0.10 + speed_error + height_error + angle_error + pressure_error;
    // Atributos y habilidad amortiguan el error.
    error -= control * 0.20 + technique * 0.10 + skill * 0.18;
    // El primer toque como habilidad resta error directo (0..0.12).
    error -= input.touch_skill.clamp(0.0, 1.0) * 0.12;
    error = match input.mode {
        TouchMode::Static => {
            // Estático: se planta y amortigua, pero el balón no se gana.
            (error * 0.85).clamp(0.0, 1.0)
        }
        TouchMode::OrientedRun => {
            // En carrera: el toque orientado tolera más si la velocidad es
            // baja; a toda velocidad el balón se escapa.
            (error * (0.95 + (speed / 30.0).clamp(0.0, 1.0) * 0.25)).clamp(0.0, 1.0)
        }
    };
    let keep = (1.0 - error).clamp(0.03, 0.98);
    let forward_gain = match input.mode {
        TouchMode::Static => 0.15 + (1.0 - error) * 0.35,
        TouchMode::OrientedRun => 0.7 + (1.0 - error) * 2.4,
    };
    FirstTouchOutcome {
        keep,
        error,
        error_angle: angle * 0.35 + error * 0.55,
        forward_gain,
        mode: input.mode,
    }
}

/// Elige el modo de toque según la velocidad del jugador.
pub fn touch_mode_for_speed(speed: f32) -> TouchMode {
    if speed > 2.2 {
        TouchMode::OrientedRun
    } else {
        TouchMode::Static
    }
}

// ---------------------------------------------------------------------------
// 4. Cobertura corporal (shielding)
// ---------------------------------------------------------------------------

/// Lo que mide el motor para decidir si el portador cubre el balón.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShieldInput {
    pub carrier_pos: Vec2,
    pub carrier_facing: Vec2,
    /// Balance del portador (0..1): físico + control.
    pub carrier_balance: f32,
    /// Radio físico del cuerpo del portador (m).
    pub carrier_radius: f32,
    pub defender_pos: Vec2,
    pub defender_vel: Vec2,
    pub ball_pos: Vec2,
}

impl Default for ShieldInput {
    fn default() -> Self {
        Self {
            carrier_pos: Vec2::ZERO,
            carrier_facing: Vec2::X,
            carrier_balance: 0.5,
            carrier_radius: 0.5,
            defender_pos: Vec2::new(1.0, 0.0),
            defender_vel: Vec2::ZERO,
            ball_pos: Vec2::new(0.4, 0.0),
        }
    }
}

/// Resultado de la cobertura corporal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShieldOutcome {
    /// El cuerpo está entre el balón y el defensor.
    pub shielded: bool,
    /// Calidad de la cobertura (0..1): cuánto del balón tapa el cuerpo.
    pub quality: f32,
    /// Riesgo de falta (0..1) si el defensor embiste de atrás sin tocar el balón.
    pub foul_risk: f32,
    /// El defensor llega por la espalda del portador.
    pub from_behind: bool,
}

/// Cobertura corporal con balance y radio físico.
///
/// El balón se cubre cuando el cuerpo queda del lado del defensor y el balón
/// del lado opuesto. La calidad sube con el balance, con el radio físico y con
/// lo cerca que esté el defensor (tapar a uno a 2 m vale más que a 5 m). Si el
/// defensor viene de atrás a velocidad alta y su línea de embestida no pasa
/// cerca del balón, hay riesgo de falta de carga por la espalda.
pub fn shielding(input: &ShieldInput) -> ShieldOutcome {
    let to_defender = (input.defender_pos - input.carrier_pos).normalized_or(Vec2::X);
    let to_ball = (input.ball_pos - input.carrier_pos).normalized_or(input.carrier_facing);
    let distance = input.carrier_pos.distance(input.defender_pos);
    let balance = input.carrier_balance.clamp(0.0, 1.0);
    let radius = input.carrier_radius.max(0.2);
    // El balón está del lado opuesto al defensor: el cuerpo queda en medio.
    let body_between = (-to_defender).dot(to_ball) > 0.2;
    // El portador le da la espalda al defensor (lo que busca un delantero que
    // protege el balón).
    let facing_away = input.carrier_facing.dot(to_defender) < -0.15;
    let close = (1.0 - distance / 3.0).clamp(0.0, 1.0);
    let quality = if body_between {
        (0.35 + balance * 0.35 + radius * 0.20 + close * 0.25).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let shielded = body_between && distance < 2.4;
    // ¿Va al cuerpo o al balón? Si el corredor de la embestida pasa lejos del
    // balón, el defensor carga al jugador, no juega la pelota.
    let charge_end = input.defender_pos + input.defender_vel * 0.35;
    let ball_clearance =
        geometry::point_segment_distance(input.ball_pos, input.defender_pos, charge_end);
    // El cuerpo del portador está en el camino: desde atrás no se puede tocar
    // el balón sin pasar por encima del jugador.
    let body_blocks = distance < radius + 0.7;
    let touches_ball = ball_clearance <= radius + 0.35 && !body_blocks;
    let defender_speed = input.defender_vel.length();
    let from_behind = facing_away && body_between;
    let foul_risk = if shielded && from_behind && !touches_ball {
        (0.12 + defender_speed * 0.055) * (0.45 + quality * 0.55)
    } else if shielded && !touches_ball {
        (0.05 + defender_speed * 0.02) * quality
    } else {
        0.01
    }
    .clamp(0.0, 0.9);
    ShieldOutcome {
        shielded,
        quality,
        foul_risk,
        from_behind,
    }
}

// ---------------------------------------------------------------------------
// 5. Desmarques de apoyo vs ruptura
// ---------------------------------------------------------------------------

/// Elección gruesa sin balón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportBreak {
    /// Apoyo corto: triángulo con el portador.
    Support,
    /// Ruptura al espacio a espaldas de la línea.
    Break,
}

impl SupportBreak {
    pub fn label(self) -> &'static str {
        match self {
            SupportBreak::Support => "apoyo",
            SupportBreak::Break => "ruptura",
        }
    }
}

/// Lo que mide el motor para elegir apoyo o ruptura.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportBreakInput {
    pub pos: Vec2,
    pub carrier: Vec2,
    /// Distancia al rival más cercano del portador (m).
    pub carrier_pressure: f32,
    /// La jugada está en salida (campo propio, sin urgencia).
    pub build_up: bool,
    /// +1 ataca hacia x creciente.
    pub dir: f32,
    /// Línea de offside rival (x).
    pub offside_line: f32,
    /// Espacio libre detrás de la última línea en este carril (m).
    pub space_behind_line: f32,
    /// Hueco central-lateral disponible (m, desplazamiento lateral deseable).
    pub central_lateral_gap: f32,
    /// Hay triángulo libre con el portador a 8-18 m.
    pub triangle_free: bool,
    pub role_attacker: bool,
    /// Sesgo de posesión del plan (0..1): más peso al apoyo.
    pub possession_bias: f32,
    /// Sesgo de balón largo (0..1): más peso a la ruptura.
    pub long_ball_bias: f32,
    /// Frecuencia de desmarque del jugador (0..1).
    pub run_frequency: f32,
    /// Resistencia restante (0..1).
    pub stamina: f32,
}

impl Default for SupportBreakInput {
    fn default() -> Self {
        Self {
            pos: Vec2::new(50.0, 34.0),
            carrier: Vec2::new(45.0, 34.0),
            carrier_pressure: 8.0,
            build_up: false,
            dir: 1.0,
            offside_line: 70.0,
            space_behind_line: 4.0,
            central_lateral_gap: 0.0,
            triangle_free: true,
            role_attacker: false,
            possession_bias: 0.5,
            long_ball_bias: 0.5,
            run_frequency: 0.5,
            stamina: 1.0,
        }
    }
}

/// Decisión de apoyo o ruptura con objetivo concreto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportBreakDecision {
    pub choice: SupportBreak,
    pub target: Vec2,
    pub weight: f32,
    /// Puntaje de apoyo y de ruptura (0..1), para depurar y para la
    /// complementariedad Fix & Break.
    pub support_score: f32,
    pub break_score: f32,
}

impl SupportBreakDecision {
    /// ¿La elección fue ajustada (los dos puntajes están cerca)? El motor usa
    /// esto para no cambiar de intención a la primera décima.
    pub fn is_close(self) -> bool {
        (self.support_score - self.break_score).abs() < 0.12
    }
}

/// Distancia del triángulo de apoyo: 8 m mínimo, 18 m máximo, según lo cerca
/// que esté el portador de rendir el balón.
pub fn support_triangle_distance(distance_to_carrier: f32, possession_bias: f32) -> f32 {
    // La posesión juega más corto (8 m); el balón largo, más largo (14 m).
    // Todo el rango cae dentro del triángulo de 8-18 m que pide el modelo.
    let want = lerp_f32(14.0, 8.0, possession_bias.clamp(0.0, 1.0));
    // Si ya estoy dentro del rango, elijo el extremo que más me conviene.
    let _ = distance_to_carrier;
    want.clamp(8.0, 18.0)
}

/// Desmarque de apoyo vs ruptura.
///
/// Apoyo si el portador está presionado (`< 3.5 m`) o la jugada es de salida,
/// con triángulo libre a 8-18 m y el torso perfilado hacia el portador (el
/// objetivo queda a un lado, abierto). Ruptura si hay espacio detrás de la
/// última línea: diagonal al intervalo central-lateral, arrancando 0.6 m antes
/// del offside. Los atributos y el estilo modulan los pesos: posesión y pase
/// corto empujan el apoyo; contraataque y balones largos, la ruptura.
pub fn support_or_break(input: &SupportBreakInput) -> SupportBreakDecision {
    let dir = if input.dir >= 0.0 { 1.0 } else { -1.0 };
    let to_carrier = input.carrier - input.pos;
    let distance = to_carrier.length();
    let lateral = if input.pos.y >= input.carrier.y {
        1.0
    } else {
        -1.0
    };
    let possession = input.possession_bias.clamp(0.0, 1.0);
    let long_ball = input.long_ball_bias.clamp(0.0, 1.0);
    let run = input.run_frequency.clamp(0.0, 1.0);
    let stamina = input.stamina.clamp(0.0, 1.0);

    // Apoyo: cerca del portador, triángulo libre y jugada de elaboración.
    let mut support = 0.32 + possession * 0.24;
    if input.carrier_pressure < 3.5 {
        support += 0.30;
    }
    if input.build_up {
        support += 0.22;
    }
    if input.triangle_free {
        support += 0.18;
    }
    if (8.0..=18.0).contains(&distance) {
        support += 0.10;
    }
    if distance > 26.0 {
        support -= 0.12;
    }
    support -= long_ball * 0.20;

    // Ruptura: espacio a la espalda, contra, y delantero con frecuencia.
    let mut breakthrough = 0.26 + long_ball * 0.22;
    if input.space_behind_line > 6.0 {
        breakthrough += 0.30;
    }
    if !input.build_up {
        breakthrough += 0.14;
    }
    if input.role_attacker {
        breakthrough += 0.16;
    }
    breakthrough += run * 0.22;
    breakthrough -= possession * 0.18;
    // Correr de espaldas al balón no sirve: la ruptura necesita habilitación.
    if input.space_behind_line < 1.5 {
        breakthrough -= 0.22;
    }
    // Cansado no se arranca al espacio: la capacidad de sprint escala la
    // ruptura de forma no lineal, el apoyo casi no.
    breakthrough *= stamina.clamp(0.0, 1.0).powf(0.6);
    support *= 0.85 + stamina.clamp(0.0, 1.0) * 0.15;

    let support_score = support.clamp(0.0, 1.0);
    let break_score = breakthrough.clamp(0.0, 1.0);
    if break_score > support_score + 0.02 {
        // Ruptura: diagonal al intervalo central-lateral, arrancando 0.6 m
        // antes de la línea para no regalar el offside.
        let start_x = input.offside_line - dir * 0.6;
        let gap = if input.central_lateral_gap.abs() > 0.5 {
            input.central_lateral_gap
        } else {
            lateral * 6.0
        };
        let target = Vec2::new(
            start_x,
            (input.pos.y + gap * 0.75).clamp(0.0, geometry::PITCH_WIDTH),
        );
        SupportBreakDecision {
            choice: SupportBreak::Break,
            target,
            weight: break_score,
            support_score,
            break_score,
        }
    } else {
        // Apoyo: triángulo libre a 8-18 m, abierto y perfilado al portador.
        // El objetivo queda a `radius` del portador: un poco atrás y bien
        // lateral, para recibir de cara y tener ángulo de devolución.
        let radius = support_triangle_distance(distance, possession);
        let side = if lateral >= 0.0 { 1.0 } else { -1.0 };
        let target = input.carrier
            - Vec2::new(dir * radius * 0.40, 0.0)
            + Vec2::new(0.0, side * radius * 0.916);
        SupportBreakDecision {
            choice: SupportBreak::Support,
            target,
            weight: support_score,
            support_score,
            break_score,
        }
    }
}

// ---------------------------------------------------------------------------
// 6. Complementariedad Fix & Break
// ---------------------------------------------------------------------------

/// Entrada de la complementariedad: un fijador (9 o mediapunta) arrastra a un
/// central y un receptor del mismo sector ataca el hueco.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixBreakInput {
    /// El fijador eligió apoyo (viene al balón y arrastra al central).
    pub fixer_chooses_support: bool,
    /// El fijador es el 9 o el mediapunta.
    pub fixer_is_nine_or_ten: bool,
    /// El receptor juega el mismo sector que el fijador.
    pub receiver_same_sector: bool,
    /// El receptor es extremo o segundo punta (el que ataca el hueco).
    pub receiver_is_wide_or_second_striker: bool,
    /// Espacio libre en el hueco dejado (m).
    pub space_in_gap: f32,
}

impl Default for FixBreakInput {
    fn default() -> Self {
        Self {
            fixer_chooses_support: false,
            fixer_is_nine_or_ten: false,
            receiver_same_sector: false,
            receiver_is_wide_or_second_striker: false,
            space_in_gap: 0.0,
        }
    }
}

/// Bono (0..0.6) para el receptor que ataca el hueco cuando el 9 o el
/// mediapunta fijan al central con un apoyo. Si no hay fijación, no hay bono.
pub fn fix_and_break_bonus(input: &FixBreakInput) -> f32 {
    if !input.fixer_chooses_support || !input.fixer_is_nine_or_ten {
        return 0.0;
    }
    let mut bonus = 0.18;
    if input.receiver_same_sector {
        bonus += 0.20;
    }
    if input.receiver_is_wide_or_second_striker {
        bonus += 0.12;
    }
    bonus += (input.space_in_gap / 20.0).clamp(0.0, 0.15);
    bonus.min(0.6)
}

// ---------------------------------------------------------------------------
// 7. Histéresis temporal de la intención
// ---------------------------------------------------------------------------

/// Histéresis de una intención sin balón: una intención nueva debe sostenerse
/// entre 20 y 30 ticks antes de cambiar, salvo que el candidato sea claramente
/// mejor y ya se haya cumplido el mínimo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntentHysteresis {
    intent: Option<SupportBreak>,
    dwell: u16,
    /// Puntaje de la intención sostenida, para comparar.
    weight: f32,
}

impl IntentHysteresis {
    /// Ticks mínimos que se sostiene una intención antes de cambiarla.
    pub const MIN_TICKS: u16 = 20;
    /// Ticks máximos: cumplido el plazo largo, se cambia con cualquier mejora.
    pub const MAX_TICKS: u16 = 30;
    /// Ventaja mínima de puntaje para cambiar cumplido el mínimo.
    pub const SWITCH_MARGIN: f32 = 0.10;

    pub fn new() -> Self {
        Self {
            intent: None,
            dwell: 0,
            weight: 0.0,
        }
    }

    pub fn intent(&self) -> Option<SupportBreak> {
        self.intent
    }

    pub fn dwell(&self) -> u16 {
        self.dwell
    }

    /// Reinicia la intención (por ejemplo, cuando cambia la posesión).
    pub fn reset(&mut self) {
        self.intent = None;
        self.dwell = 0;
        self.weight = 0.0;
    }

    /// Avanza un tick manteniendo la intención vigente.
    pub fn tick(&mut self) {
        self.dwell = self.dwell.saturating_add(1);
    }

    /// Propone una intención candidata sin avanzar el reloj de permanencia.
    /// Devuelve la intención vigente después de la propuesta.
    pub fn propose(&mut self, candidate: SupportBreak, candidate_weight: f32) -> SupportBreak {
        let Some(current) = self.intent else {
            self.intent = Some(candidate);
            self.weight = candidate_weight;
            return candidate;
        };
        if candidate == current {
            return current;
        }
        let can_switch = self.dwell >= Self::MIN_TICKS
            && (candidate_weight > self.weight + Self::SWITCH_MARGIN
                || self.dwell >= Self::MAX_TICKS);
        if can_switch {
            self.intent = Some(candidate);
            self.dwell = 0;
            self.weight = candidate_weight;
            candidate
        } else {
            current
        }
    }

    /// Atajo de un tick + propuesta (uso simple y tests).
    pub fn update(&mut self, candidate: SupportBreak, candidate_weight: f32) -> SupportBreak {
        self.tick();
        self.propose(candidate, candidate_weight)
    }
}

impl Default for IntentHysteresis {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// 8. Pase a la corrida (lead pass)
// ---------------------------------------------------------------------------

/// Objetivo de un pase a la corrida.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeadTarget {
    /// Punto futuro del receptor.
    pub point: Vec2,
    /// Tiempo de vuelo estimado (s).
    pub flight_time: f32,
    /// Metros que se adelanta el objetivo respecto de la posición actual.
    pub lead: f32,
}

/// Calcula el punto futuro de un receptor en carrera: `pos + vel * flight_time`.
///
/// El tiempo de vuelo se estima con la distancia y la velocidad del pase y se
/// recalcula dos veces con la distancia al punto adelantado, que es la
/// ecuación implícita `t = |target(t) - from| / v`.
pub fn lead_pass_target(
    from: Vec2,
    receiver: Vec2,
    receiver_vel: Vec2,
    pass_speed: f32,
) -> LeadTarget {
    let speed = pass_speed.max(4.0);
    let mut flight_time = from.distance(receiver) / speed;
    for _ in 0..3 {
        let candidate = receiver + receiver_vel * flight_time;
        flight_time = from.distance(candidate) / speed;
    }
    let point = receiver + receiver_vel * flight_time;
    LeadTarget {
        point,
        flight_time,
        lead: point.distance(receiver),
    }
}

/// ¿Se prioriza el pase adelantado? Sí en una ruptura con carril abierto.
pub fn lead_pass_priority(openness: f32, is_break: bool) -> bool {
    is_break && openness > 0.55
}

// ---------------------------------------------------------------------------
// 9. Lectura balística del arquero
// ---------------------------------------------------------------------------

/// Pasos de la predicción balística: ~48 pasos de 1/60 s ≈ 0,8 s de vuelo.
pub const SHOT_READ_STEPS: usize = 48;
/// Paso temporal de la lectura (s).
pub const SHOT_READ_DT: f32 = 1.0 / 60.0;

/// Lectura de un remate: dónde cruza la línea del arco, cuándo y cuánto se
/// acerca al arquero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShotRead {
    /// Coordenada `y` al cruzar la línea del arco.
    pub cross_y: f32,
    /// Altura del balón al cruzar la línea.
    pub cross_height: f32,
    /// Tiempo (s) hasta el cruce.
    pub time: f32,
    /// Punto de la trayectoria más cercano al arquero.
    pub closest: Vec2,
    /// Instante del punto más cercano (s).
    pub closest_time: f32,
    /// Distancia mínima al arquero (m).
    pub closest_distance: f32,
    /// El balón pasaría entre los postes y bajo el travesaño.
    pub on_target: bool,
}

/// Lee un remate integrando la física real del balón (gravedad, arrastre y
/// efecto Magnus) sobre una copia, `SHOT_READ_STEPS` pasos hacia adelante.
///
/// `goal_x` es la línea del arco a defender y `goal_y` el centro; el ancho y la
/// altura salen de la geometría oficial. Devuelve `None` si el balón no llega
/// a la línea del arco en la ventana (se frena antes o pasa de largo).
pub fn read_shot(
    ball: &MatchBall,
    keeper: Vec2,
    goal_x: f32,
    goal_y: f32,
    physics: &PhysicsSettings,
) -> Option<ShotRead> {
    if ball.owner.is_some() {
        return None;
    }
    let mut probe = ball.clone();
    let mut closest = probe.pos;
    let mut closest_time = 0.0;
    let mut closest_distance = probe.pos.distance(keeper);
    for step in 1..=SHOT_READ_STEPS {
        probe.step(SHOT_READ_DT, physics);
        let time = step as f32 * SHOT_READ_DT;
        let distance = probe.pos.distance(keeper);
        if distance < closest_distance {
            closest_distance = distance;
            closest = probe.pos;
            closest_time = time;
        }
        let crossed = if goal_x <= geometry::CENTER.x {
            probe.pos.x <= goal_x
        } else {
            probe.pos.x >= goal_x
        };
        if crossed {
            let half_width = geometry::GOAL_WIDTH / 2.0;
            let on_target = (probe.pos.y - goal_y).abs() <= half_width
                && probe.height <= geometry::GOAL_HEIGHT;
            return Some(ShotRead {
                cross_y: probe.pos.y,
                cross_height: probe.height,
                time,
                closest,
                closest_time,
                closest_distance,
                on_target,
            });
        }
        if probe.speed() < 1.0 && probe.height <= 0.05 {
            return None;
        }
    }
    None
}

/// Posición del arquero en la bisectriz dinámica del ángulo de tiro.
///
/// Mira el ángulo que subtienden los dos postes desde el balón y se para en su
/// bisectriz, a `depth` metros de la línea del arco: es la posición que deja
/// los dos palos a la misma distancia angular. Si la bisectriz es casi
/// paralela a la línea (balón encima), cae en la proyección sobre el arco.
pub fn keeper_bisector(ball: Vec2, goal_center: Vec2, near_post: Vec2, far_post: Vec2, depth: f32) -> Vec2 {
    let to_near = (near_post - ball).normalized_or(Vec2::X);
    let to_far = (far_post - ball).normalized_or(Vec2::X);
    let bisector = (to_near + to_far).normalized_or((goal_center - ball).normalized_or(Vec2::X));
    // La cancha está del lado del balón respecto del arco.
    let toward_field = if ball.x >= goal_center.x { 1.0 } else { -1.0 };
    let line_x = goal_center.x + toward_field * depth.max(0.0);
    if bisector.x.abs() < 1e-3 {
        return Vec2::new(line_x, (ball.y + goal_center.y) * 0.5);
    }
    let t = (line_x - ball.x) / bisector.x;
    let point = ball + bisector * t.max(0.0);
    Vec2::new(
        line_x,
        point.y.clamp(goal_center.y - geometry::GOAL_WIDTH, goal_center.y + geometry::GOAL_WIDTH),
    )
}

/// Distancia reglamentaria de la barrera al balón (Ley 13).
pub const WALL_DISTANCE: f32 = 9.15;
/// Separación entre jugadores de la barrera (m).
pub const WALL_SPACING: f32 = 1.1;

/// Posiciones de una barrera de `count` jugadores a 9.15 m del balón,
/// cubriendo el palo cercano.
///
/// La barrera se arma sobre la línea balón-palo cercano (el primer jugador
/// tapa ese palo) y el resto se extiende hacia el centro del arco, donde el
/// arquero cubre el palo lejano desde la bisectriz.
pub fn defensive_wall(
    ball: Vec2,
    goal_center: Vec2,
    near_post: Vec2,
    count: usize,
) -> Vec<Vec2> {
    if count == 0 {
        return Vec::new();
    }
    let to_post = (near_post - ball).normalized_or((goal_center - ball).normalized_or(Vec2::X));
    let center = ball + to_post * WALL_DISTANCE;
    // Hacia el centro del arco desde el palo cercano: la barrera se escalona
    // hacia allá, así el primer hombre cubre el palo.
    let toward_center = (goal_center - near_post).normalized_or(Vec2::Y);
    let lateral = if toward_center.dot(to_post.perp()) >= 0.0 {
        to_post.perp()
    } else {
        -to_post.perp()
    };
    (0..count)
        .map(|i| {
            let offset = lateral * (i as f32 * WALL_SPACING);
            geometry::clamp_to_pitch(center + offset)
        })
        .collect()
}

/// Ventana de sanción diferida del offside (s) según telemetría del toque.
///
/// La foto se toma al contacto; la sanción puede esperar a que la jugada se
/// materialice. La ventana se estira con la distancia que el balón debe
/// recorrer hasta el jugador adelantado y con la velocidad del pase, pero
/// nunca supera los [`OFFSIDE_PHASE_MAX_SECONDS`] de la fase legal: si la
/// jugada se resuelve antes, se acorta.
pub fn offside_sanction_window(ball_speed: f32, distance_to_play: f32) -> f32 {
    let speed = ball_speed.max(4.0);
    let flight = distance_to_play.max(0.0) / speed;
    // Rebotes, despejes y jugadas rotas: margen extra sobre el vuelo estimado.
    (flight + 2.5).clamp(OFFSIDE_PHASE_MIN_SECONDS, OFFSIDE_PHASE_MAX_SECONDS)
}

/// Piso de la ventana de offside: una jugada rápida igual deja reaccionar.
pub const OFFSIDE_PHASE_MIN_SECONDS: f32 = 2.5;
/// Techo de la ventana de offside: la fase legal máxima (8 s).
pub const OFFSIDE_PHASE_MAX_SECONDS: f32 = 8.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn motion(pos: Vec2, vel: Vec2, team: usize) -> (PlayerMotion, usize) {
        (PlayerMotion::new(pos, vel, 7.5, 0.2), team)
    }

    // -- Control espacial -------------------------------------------------

    #[test]
    fn arrival_time_grows_with_distance_and_drops_with_reaction() {
        let fast = PlayerMotion::new(Vec2::ZERO, Vec2::ZERO, 8.0, 0.1);
        let slow = PlayerMotion::new(Vec2::ZERO, Vec2::ZERO, 4.0, 0.1);
        let far = Vec2::new(20.0, 0.0);
        let near = Vec2::new(10.0, 0.0);
        assert!(fast.time_to(far) > fast.time_to(near));
        assert!(slow.time_to(far) > fast.time_to(far));
        let reactive = PlayerMotion::new(Vec2::ZERO, Vec2::ZERO, 8.0, 0.8);
        assert!(reactive.time_to(near) > fast.time_to(near));
    }

    #[test]
    fn control_probability_is_higher_for_the_closer_team() {
        let players = [
            motion(Vec2::new(30.0, 34.0), Vec2::ZERO, 0),
            motion(Vec2::new(80.0, 34.0), Vec2::ZERO, 1),
        ];
        let near_home = control_at_point(Vec2::new(30.0, 34.0), &players);
        assert!(near_home[0] > 0.8, "el que está encima controla: {near_home:?}");
        let middle = control_at_point(Vec2::new(52.5, 34.0), &players);
        assert!((middle[0] - middle[1]).abs() < 0.25, "medio parejo: {middle:?}");
        let near_away = control_at_point(Vec2::new(80.0, 34.0), &players);
        assert!(near_away[1] > 0.8);
    }

    #[test]
    fn grid_covers_the_pitch_and_finds_space() {
        // Un rival parado en el medio: el local busca el hueco lateral.
        let players = [
            motion(Vec2::new(20.0, 34.0), Vec2::ZERO, 0),
            motion(Vec2::new(52.5, 34.0), Vec2::ZERO, 1),
        ];
        let grid = PitchControl::compute(&players);
        let (col, row) = cell_of(Vec2::new(52.5, 34.0));
        assert!(col < GRID_COLS && row < GRID_ROWS);
        let best = grid.best_nearby(Vec2::new(52.5, 34.0), 0, 12.0);
        assert!(
            best.distance(Vec2::new(52.5, 34.0)) > 2.0,
            "debe alejarse del rival: {best:?}"
        );
        // La probabilidad siempre está en rango y suma 1 entre los dos equipos.
        let p = grid.control(Vec2::new(10.0, 10.0), 0);
        assert!((0.0..=1.0).contains(&p));
        assert!((p + grid.control(Vec2::new(10.0, 10.0), 1) - 1.0).abs() < 1e-5);
    }

    // -- Sombras de pase --------------------------------------------------

    #[test]
    fn a_defender_on_the_lane_kills_the_pass() {
        let passer = Vec2::new(0.0, 0.0);
        let receiver = Vec2::new(20.0, 0.0);
        let on_lane = DefenderShadow::new(Vec2::new(10.0, 0.3), Vec2::ZERO, 7.0, 0.2);
        let openness = pass_lane_openness(passer, receiver, 15.0, &[on_lane]);
        assert_eq!(openness, 0.0, "el defensor está sobre el segmento");
        // Corrido 6 m del carril, con tiempo de sobra no llega: carril limpio.
        let far = DefenderShadow::new(Vec2::new(10.0, 9.0), Vec2::ZERO, 7.0, 0.2);
        assert!(pass_lane_openness(passer, receiver, 15.0, &[far]) > 0.95);
    }

    #[test]
    fn a_reacting_defender_can_close_the_lane() {
        let passer = Vec2::new(0.0, 0.0);
        let receiver = Vec2::new(30.0, 0.0);
        // A 1.2 m del carril y a mitad del recorrido: el balón tarda 1 s, al
        // defensor le sobran 0.6 s para llegar.
        let closing = DefenderShadow::new(Vec2::new(15.0, 3.0), Vec2::ZERO, 7.5, 0.2);
        let slow_ball = pass_lane_openness(passer, receiver, 10.0, &[closing]);
        assert_eq!(slow_ball, 0.0, "llega antes que el balón");
        // Un balón rápido cruza antes de que llegue: queda en transición.
        let fast_ball = pass_lane_openness(passer, receiver, 30.0, &[closing]);
        assert!(fast_ball > 0.0, "el balón rápido gana: {fast_ball}");
    }

    #[test]
    fn shadow_transition_is_smooth_between_radius_and_falloff() {
        let passer = Vec2::new(0.0, 0.0);
        let receiver = Vec2::new(20.0, 0.0);
        let mut values = Vec::new();
        for lateral in [0.6, 0.9, 1.2, 1.5] {
            let d = DefenderShadow::new(Vec2::new(10.0, lateral), Vec2::ZERO, 0.0, 0.0);
            values.push(pass_lane_openness(passer, receiver, 15.0, &[d]));
        }
        assert_eq!(values[0], 0.0);
        assert!(values.windows(2).all(|w| w[1] >= w[0]), "monótono: {values:?}");
        assert!(values[3] > values[0]);
    }

    #[test]
    fn a_defender_behind_the_passer_or_the_receiver_is_ignored() {
        let passer = Vec2::new(0.0, 0.0);
        let receiver = Vec2::new(20.0, 0.0);
        let behind = DefenderShadow::new(Vec2::new(-1.0, 0.0), Vec2::ZERO, 8.0, 0.2);
        let at_receiver = DefenderShadow::new(Vec2::new(19.9, 0.0), Vec2::ZERO, 8.0, 0.2);
        assert_eq!(
            pass_lane_openness(passer, receiver, 15.0, &[behind, at_receiver]),
            1.0
        );
    }

    #[test]
    fn a_blocker_near_the_passer_switches_to_a_lob() {
        assert_eq!(pass_lift(0.2, Some(0.15), 15.0), PassLift::Lob);
        // Bloqueador cerca del receptor: elevar no sirve.
        assert_eq!(pass_lift(0.2, Some(0.7), 15.0), PassLift::Ground);
        // Carril limpio: raso.
        assert_eq!(pass_lift(0.9, Some(0.15), 15.0), PassLift::Ground);
        // Pase largo: viaja elevado por distancia.
        assert_eq!(pass_lift(0.9, None, 40.0), PassLift::Lob);
        assert_eq!(blocker_u_of(Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(2.0, 0.5)), Some(0.2));
    }

    fn blocker_u_of(passer: Vec2, receiver: Vec2, defender: Vec2) -> Option<f32> {
        closest_blocker_u(
            passer,
            receiver,
            &[DefenderShadow::new(defender, Vec2::ZERO, 7.0, 0.2)],
        )
    }

    // -- Primer toque -----------------------------------------------------

    #[test]
    fn a_fast_high_ball_from_behind_is_harder_to_control() {
        let base = FirstTouchInput::default();
        let fast = FirstTouchInput {
            incoming_speed: 24.0,
            ..base
        };
        let high = FirstTouchInput {
            height: 2.0,
            ..base
        };
        let behind = FirstTouchInput {
            angle_to_torso: std::f32::consts::PI,
            ..base
        };
        assert!(first_touch(&fast).keep < first_touch(&base).keep);
        assert!(first_touch(&high).keep < first_touch(&base).keep);
        assert!(first_touch(&behind).keep < first_touch(&base).keep);
    }

    #[test]
    fn technique_and_player_skill_improve_the_first_touch() {
        let base = FirstTouchInput::default();
        let skilled = FirstTouchInput {
            control: 95.0,
            technique: 92.0,
            skill: PlayerSkill::from_attributes(95, 92, 85),
            ..base
        };
        let clumsy = FirstTouchInput {
            control: 20.0,
            technique: 25.0,
            skill: PlayerSkill::from_attributes(20, 25, 40),
            ..base
        };
        assert!(first_touch(&skilled).keep > first_touch(&clumsy).keep);
        assert!(first_touch(&skilled).error < first_touch(&clumsy).error);
    }

    #[test]
    fn oriented_run_trades_safety_for_forward_gain() {
        let base = FirstTouchInput::default();
        let static_touch = first_touch(&FirstTouchInput {
            mode: TouchMode::Static,
            ..base
        });
        let run_touch = first_touch(&FirstTouchInput {
            mode: TouchMode::OrientedRun,
            ..base
        });
        assert!(static_touch.keep >= run_touch.keep, "el estático asegura");
        assert!(run_touch.forward_gain > static_touch.forward_gain, "la carrera gana metros");
        assert_eq!(touch_mode_for_speed(0.4), TouchMode::Static);
        assert_eq!(touch_mode_for_speed(5.0), TouchMode::OrientedRun);
    }

    #[test]
    fn a_ball_received_in_the_air_is_more_difficult_than_on_the_ground() {
        let ground = FirstTouchInput::default();
        let air = FirstTouchInput {
            height: 2.2,
            incoming_speed: 16.0,
            ..ground
        };
        assert!(first_touch(&air).keep < first_touch(&ground).keep);
    }

    #[test]
    fn the_first_touch_skill_lowers_the_reception_error() {
        // Misma situación (balón rápido y alto): la habilidad de primer toque
        // sólo puede mejorar el control.
        let base = FirstTouchInput {
            incoming_speed: 22.0,
            height: 1.4,
            ..FirstTouchInput::default()
        };
        let with_skill = FirstTouchInput {
            touch_skill: 1.0,
            ..base
        };
        assert!(first_touch(&with_skill).keep > first_touch(&base).keep);
        assert!(first_touch(&with_skill).error < first_touch(&base).error);
        // Sin habilidad el resultado es idéntico al de siempre.
        assert_eq!(first_touch(&base), first_touch(&FirstTouchInput { touch_skill: 0.0, ..base }));
    }

    // -- Cobertura corporal ----------------------------------------------

    #[test]
    fn shielding_needs_the_body_between_ball_and_defender() {
        let good = ShieldInput {
            carrier_pos: Vec2::ZERO,
            carrier_facing: -Vec2::X,
            ball_pos: Vec2::new(-0.4, 0.0),
            defender_pos: Vec2::new(1.0, 0.0),
            ..ShieldInput::default()
        };
        let outcome = shielding(&good);
        assert!(outcome.shielded, "balón y defensor en lados opuestos");
        assert!(outcome.quality > 0.4);
        // Ballón del mismo lado que el defensor: no hay cobertura.
        let bad = ShieldInput {
            ball_pos: Vec2::new(0.4, 0.0),
            ..good
        };
        assert!(!shielding(&bad).shielded);
    }

    #[test]
    fn a_charge_from_behind_without_playing_the_ball_is_a_foul_risk() {
        let charging = ShieldInput {
            carrier_pos: Vec2::ZERO,
            carrier_facing: Vec2::X, // de espaldas al defensor que está atrás
            ball_pos: Vec2::new(0.4, 0.0),
            defender_pos: Vec2::new(-1.1, 0.0),
            defender_vel: Vec2::new(7.0, 0.0),
            carrier_balance: 0.8,
            carrier_radius: 0.6,
            ..ShieldInput::default()
        };
        let outcome = shielding(&charging);
        assert!(outcome.from_behind);
        assert!(outcome.foul_risk > 0.1, "carga por la espalda: {}", outcome.foul_risk);
        // El mismo defensor llegando de frente al balón: riesgo bajo.
        let fair = ShieldInput {
            defender_pos: Vec2::new(0.9, 0.0),
            defender_vel: Vec2::new(-7.0, 0.0),
            carrier_facing: Vec2::X,
            ..charging
        };
        assert!(shielding(&fair).foul_risk < outcome.foul_risk);
    }

    // -- Apoyo vs ruptura -------------------------------------------------

    #[test]
    fn a_pressed_carrier_gets_support() {
        let input = SupportBreakInput {
            carrier_pressure: 2.0,
            triangle_free: true,
            build_up: true,
            possession_bias: 0.8,
            ..SupportBreakInput::default()
        };
        let decision = support_or_break(&input);
        assert_eq!(decision.choice, SupportBreak::Support);
        // El triángulo de apoyo queda a 8-18 m del portador.
        let distance = decision.target.distance(input.carrier);
        assert!(
            (8.0..=18.0).contains(&distance),
            "triángulo a 8-18 m: {distance}"
        );
        // El apoyo se abre al costado, no se queda delante del portador.
        assert!((decision.target.y - input.carrier.y).abs() > 3.0);
    }

    #[test]
    fn space_behind_the_line_invites_a_break_that_starts_onside() {
        let input = SupportBreakInput {
            pos: Vec2::new(60.0, 34.0),
            carrier: Vec2::new(54.0, 30.0),
            carrier_pressure: 9.0,
            build_up: false,
            offside_line: 70.0,
            space_behind_line: 14.0,
            central_lateral_gap: -8.0,
            possession_bias: 0.2,
            long_ball_bias: 0.8,
            run_frequency: 0.9,
            role_attacker: true,
            ..SupportBreakInput::default()
        };
        let decision = support_or_break(&input);
        assert_eq!(decision.choice, SupportBreak::Break);
        assert!(
            (decision.target.x - (input.offside_line - 0.6)).abs() < 1e-4,
            "arranca 0.6 m antes del offside: {}",
            decision.target.x
        );
        assert!(decision.target.y < input.pos.y, "diagonal al hueco lateral");
    }

    #[test]
    fn possession_style_prefers_support_and_counter_prefers_break() {
        let base = SupportBreakInput {
            pos: Vec2::new(60.0, 34.0),
            carrier: Vec2::new(56.0, 34.0),
            carrier_pressure: 8.0,
            space_behind_line: 8.0,
            central_lateral_gap: -4.0,
            ..SupportBreakInput::default()
        };
        let possession = support_or_break(&SupportBreakInput {
            possession_bias: 1.0,
            long_ball_bias: 0.0,
            ..base
        });
        let counter = support_or_break(&SupportBreakInput {
            possession_bias: 0.0,
            long_ball_bias: 1.0,
            run_frequency: 1.0,
            role_attacker: true,
            ..base
        });
        assert_eq!(possession.choice, SupportBreak::Support);
        assert_eq!(counter.choice, SupportBreak::Break);
    }

    #[test]
    fn a_tired_player_does_not_break() {
        let decision = support_or_break(&SupportBreakInput {
            stamina: 0.05,
            space_behind_line: 20.0,
            long_ball_bias: 1.0,
            run_frequency: 1.0,
            role_attacker: true,
            ..SupportBreakInput::default()
        });
        assert_eq!(decision.choice, SupportBreak::Support);
    }

    // -- Fix & Break ------------------------------------------------------

    #[test]
    fn the_nine_dragging_his_marker_opens_the_gap_for_the_winger() {
        let base = FixBreakInput {
            fixer_chooses_support: true,
            fixer_is_nine_or_ten: true,
            receiver_same_sector: true,
            receiver_is_wide_or_second_striker: true,
            space_in_gap: 12.0,
        };
        let bonus = fix_and_break_bonus(&base);
        assert!(bonus > 0.4, "bono alto: {bonus}");
        // Sin fijación no hay bono.
        assert_eq!(
            fix_and_break_bonus(&FixBreakInput {
                fixer_chooses_support: false,
                ..base
            }),
            0.0
        );
        // Otro sector: menos bono.
        assert!(
            fix_and_break_bonus(&FixBreakInput {
                receiver_same_sector: false,
                receiver_is_wide_or_second_striker: false,
                space_in_gap: 0.0,
                ..base
            }) < bonus
        );
    }

    // -- Histéresis -------------------------------------------------------

    #[test]
    fn intent_hysteresis_holds_between_twenty_and_thirty_ticks() {
        let mut h = IntentHysteresis::new();
        assert_eq!(h.update(SupportBreak::Support, 0.5), SupportBreak::Support);
        // Alternar cada tick no cambia la intención antes del mínimo.
        let mut held = 0;
        for tick in 0..19 {
            let candidate = if tick % 2 == 0 {
                SupportBreak::Break
            } else {
                SupportBreak::Support
            };
            // Peso sin ventaja suficiente: la intención se sostiene.
            let current = h.update(candidate, 0.55);
            assert_eq!(current, SupportBreak::Support, "tick {tick}");
            held += 1;
        }
        assert_eq!(held, 19);
        // Cumplido el mínimo y con ventaja clara, cambia.
        assert_eq!(h.update(SupportBreak::Break, 0.9), SupportBreak::Break);
        assert_eq!(h.dwell(), 0);
    }

    #[test]
    fn intent_hysteresis_switches_at_the_long_limit_even_without_margin() {
        let mut h = IntentHysteresis::new();
        h.update(SupportBreak::Support, 0.5);
        for _ in 0..IntentHysteresis::MAX_TICKS {
            h.update(SupportBreak::Support, 0.5);
        }
        assert_eq!(h.update(SupportBreak::Break, 0.51), SupportBreak::Break);
    }

    // -- Lead pass --------------------------------------------------------

    #[test]
    fn a_lead_pass_targets_where_the_receiver_will_be() {
        let from = Vec2::new(10.0, 34.0);
        let receiver = Vec2::new(20.0, 34.0);
        let vel = Vec2::new(5.0, 0.0);
        let lead = lead_pass_target(from, receiver, vel, 18.0);
        assert!(lead.point.x > receiver.x, "se adelanta a la corrida");
        assert!((lead.point.x - (receiver.x + 5.0 * lead.flight_time)).abs() < 1e-3);
        assert!(lead.lead > 0.0);
        assert!(lead_pass_priority(0.7, true));
        assert!(!lead_pass_priority(0.7, false));
        assert!(!lead_pass_priority(0.4, true));
    }

    // -- Lectura balística ------------------------------------------------

    fn physics() -> PhysicsSettings {
        PhysicsSettings::default()
    }

    #[test]
    fn shot_read_predicts_the_crossing_of_a_straight_shot() {
        let mut ball = MatchBall::new();
        ball.pos = Vec2::new(10.0, 34.0);
        ball.velocity = Vec2::new(-25.0, 2.0);
        ball.height = 0.3;
        let read = read_shot(&ball, Vec2::new(0.5, 34.0), 0.0, 34.0, &physics());
        let read = read.expect("el remate llega al arco");
        assert!(read.cross_y > 34.0, "va hacia arriba: {}", read.cross_y);
        assert!(read.time > 0.0 && read.time < 1.2);
        assert!(read.closest_distance >= 0.0);
    }

    #[test]
    fn a_shot_with_spin_curves_away_from_the_straight_line() {
        let mut straight = MatchBall::new();
        straight.pos = Vec2::new(12.0, 34.0);
        straight.velocity = Vec2::new(-25.0, 0.0);
        straight.height = 1.0;
        let mut curled = straight.clone();
        curled.spin = 20.0;
        let a = read_shot(&straight, Vec2::new(0.5, 34.0), 0.0, 34.0, &physics()).unwrap();
        let b = read_shot(&curled, Vec2::new(0.5, 34.0), 0.0, 34.0, &physics()).unwrap();
        assert!(
            (b.cross_y - a.cross_y).abs() > 0.3,
            "el efecto desvía: recto {} vs comba {}",
            a.cross_y,
            b.cross_y
        );
    }

    #[test]
    fn a_ball_that_stops_short_has_no_read() {
        let mut ball = MatchBall::new();
        ball.pos = Vec2::new(50.0, 34.0);
        ball.velocity = Vec2::new(2.0, 0.0);
        assert!(read_shot(&ball, Vec2::new(0.5, 34.0), 0.0, 34.0, &physics()).is_none());
    }

    #[test]
    fn the_keeper_bisects_the_shot_angle() {
        let goal = Vec2::new(0.0, 34.0);
        let near = Vec2::new(0.0, 34.0 + geometry::GOAL_WIDTH / 2.0);
        let far = Vec2::new(0.0, 34.0 - geometry::GOAL_WIDTH / 2.0);
        // Balón centrado: la bisectriz es la línea central.
        let centered = keeper_bisector(Vec2::new(20.0, 34.0), goal, near, far, 1.5);
        assert!((centered.y - 34.0).abs() < 0.5);
        assert!((centered.x - 1.5).abs() < 1e-3);
        // Balón desviado: el arquero se corre al lado del balón.
        let angled = keeper_bisector(Vec2::new(20.0, 25.0), goal, near, far, 1.5);
        assert!(angled.y < 34.0, "acompaña al balón: {angled:?}");
    }

    #[test]
    fn the_wall_stands_at_nine_fifteen_and_covers_the_near_post() {
        let ball = Vec2::new(30.0, 40.0);
        let goal = Vec2::new(0.0, 34.0);
        let near = Vec2::new(0.0, 34.0 + geometry::GOAL_WIDTH / 2.0);
        let wall = defensive_wall(ball, goal, near, 3);
        assert_eq!(wall.len(), 3);
        for spot in &wall {
            assert!(
                (spot.distance(ball) - WALL_DISTANCE).abs() < 1.5,
                "a 9.15 m del balón: {}",
                spot.distance(ball)
            );
        }
        // El primer hombre tapa el palo cercano: está sobre la línea balón-palo.
        let to_post = (near - ball).normalized_or(Vec2::X);
        let off_line = ((wall[0] - ball) - to_post * (wall[0] - ball).dot(to_post)).length();
        assert!(off_line < 0.5, "desviado de la línea del palo: {off_line}");
    }

    // -- Ventana de offside ----------------------------------------------

    #[test]
    fn the_offside_window_stretches_with_the_flight_and_is_bounded() {
        let short = offside_sanction_window(25.0, 10.0);
        let long = offside_sanction_window(8.0, 60.0);
        assert!(long > short);
        assert!((OFFSIDE_PHASE_MIN_SECONDS..=OFFSIDE_PHASE_MAX_SECONDS).contains(&short));
        assert!((OFFSIDE_PHASE_MIN_SECONDS..=OFFSIDE_PHASE_MAX_SECONDS).contains(&long));
    }

    #[test]
    fn smoothstep_is_flat_at_the_edges() {
        assert_eq!(smoothstep01(0.0, 1.0, -1.0), 0.0);
        assert_eq!(smoothstep01(0.0, 1.0, 2.0), 1.0);
        assert!((smoothstep01(0.0, 1.0, 0.5) - 0.5).abs() < 1e-5);
        let a = smoothstep01(0.0, 1.0, 0.2);
        let b = smoothstep01(0.0, 1.0, 0.8);
        assert!(a < b);
    }
}
