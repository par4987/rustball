//! Lógica pura del HUD de pelota parada y del penal jugable.
//!
//! El motor (`rb-sim`) decide la jugada: ventana de decisión en segundos
//! reales, apuntado, potencia y palo del arquero. Acá vive lo que la UI necesita
//! para mostrarla e interpretar teclado, mouse y gamepad sin abrir ventana:
//! temporizador, paso del apuntado, zonas del arco, textos del cartel y el
//! layout de los controles en pantalla (compartido por el dibujo y el
//! hit-testing del mouse).

use rb_core::math::{Rect, Vec2};
use rb_sim::{MatchEngine, MatchEventKind, PenaltyOutcome, RestartKind};

/// Velocidad del apuntado con flechas/stick, en unidades de dirección por
/// segundo (la dirección se mantiene acotada a longitud 1).
pub const AIM_SPEED: f32 = 1.8;
/// Velocidad lateral del apuntado de un penal (offset -1..1 por segundo).
pub const LATERAL_SPEED: f32 = 1.6;
/// Velocidad de la estirada del arquero (palo -1..1 por segundo).
pub const DIVE_SPEED: f32 = 2.6;
/// Segundos de carga del remate para llegar a potencia máxima.
pub const POWER_FULL_SECONDS: f32 = 0.8;
/// Potencia mínima de un remate cargado.
pub const POWER_MIN: f32 = 0.15;
/// Ancho de cada zona del arco en el indicador, como fracción del palo.
pub const ZONE_CENTER: f32 = 0.85;

/// Segundos reales que el humano tiene para decidir en cada reinicio.
///
/// Espeja la ventana por defecto del motor: 3 s en el saque inicial y 10 s en
/// el resto (el motor la expone configurable por partido con
/// `set_set_piece_decision_seconds`). Corre en tiempo real y no la consume el
/// reloj comprimido del partido.
pub fn decision_seconds(kind: RestartKind) -> f32 {
    match kind {
        RestartKind::Kickoff => 3.0,
        _ => 10.0,
    }
}

/// Nombre corto de la jugada para el cartel del HUD.
pub fn kind_label(kind: RestartKind) -> &'static str {
    match kind {
        RestartKind::Kickoff => "SAQUE INICIAL",
        RestartKind::ThrowIn => "LATERAL",
        RestartKind::GoalKick => "SAQUE DE ARCO",
        RestartKind::Corner => "CÓRNER",
        RestartKind::FreeKick => "TIRO LIBRE",
        RestartKind::Penalty => "PENAL",
    }
}

/// Fracción restante de la ventana de decisión, 0..1 (1 = recién armada).
pub fn timer_fraction(remaining: f32, total: f32) -> f32 {
    if total <= 0.0 {
        return 0.0;
    }
    (remaining / total).clamp(0.0, 1.0)
}

/// Texto del temporizador con un decimal: `"7.4 s"`.
pub fn timer_label(remaining: f32) -> String {
    format!("{:.1} s", remaining.max(0.0))
}

/// Texto de potencia en porcentaje: `"Potencia 62%"`.
pub fn power_label(power: f32) -> String {
    format!("Potencia {:>3}%", (power.clamp(0.0, 1.0) * 100.0).round() as i32)
}

/// Paso del apuntado libre (tiro libre, córner, lateral, saque de arco).
///
/// Acumula el eje pedido y acota la dirección a longitud 1: empujar en una
/// dirección gira la flecha sin que se dispare fuera de la cancha. Sin ejes la
/// dirección queda como estaba.
pub fn step_direction(current: Vec2, axes: Vec2, dt: f32) -> Vec2 {
    let base = if current.length_sq() < 0.01 {
        Vec2::new(1.0, 0.0)
    } else {
        current
    };
    let next = base + axes * (dt.max(0.0) * AIM_SPEED);
    if next.length_sq() < 0.01 {
        return base.normalized_or(Vec2::X);
    }
    next.clamp_length(1.0)
}

/// Paso del offset lateral de un penal (-1..1) o del palo del arquero.
pub fn step_lateral(current: f32, axis: f32, dt: f32, speed: f32) -> f32 {
    (current + axis * dt.max(0.0) * speed).clamp(-1.0, 1.0)
}

/// Eje y que se manda al motor para la estirada del arquero.
///
/// El motor sólo actualiza el palo cuando el movimiento supera su umbral, así
/// que el centro se manda como un valor mínimo: el arquero queda prácticamente
/// en el medio en vez de quedar pegado a la elección anterior.
pub fn keeper_axis(dive: f32) -> f32 {
    if dive.abs() >= 0.1 {
        dive
    } else if dive < 0.0 {
        -0.1
    } else {
        0.1
    }
}

/// Dirección de apuntado de un penal: `forward` es hacia dónde ataca el
/// pateador (±1) y `lateral` el offset elegido (-1..1).
pub fn penalty_aim(forward: f32, lateral: f32) -> Vec2 {
    let forward = if forward < 0.0 { -1.0 } else { 1.0 };
    Vec2::new(forward, lateral).normalized_or(Vec2::new(forward, 0.0))
}

/// Zona del arco (0 izquierda, 1 centro, 2 derecha) de un offset lateral.
pub fn zone_for_lateral(lateral: f32) -> usize {
    if lateral < -0.33 {
        0
    } else if lateral > 0.33 {
        2
    } else {
        1
    }
}

/// Offset lateral del centro de una zona del arco.
pub fn lateral_for_zone(zone: usize) -> f32 {
    match zone {
        0 => -ZONE_CENTER,
        2 => ZONE_CENTER,
        _ => 0.0,
    }
}

/// Nombre de la zona del arco vista en pantalla.
pub fn zone_label(zone: usize) -> &'static str {
    match zone {
        0 => "Izquierda",
        2 => "Derecha",
        _ => "Centro",
    }
}

/// Offset lateral en coordenadas de pantalla (positivo = derecha de la
/// cámara). La cancha se ve espejada según hacia dónde ataca el equipo: con la
/// cámara detrás del pateador, el eje +y del mundo aparece a la izquierda
/// cuando se ataca hacia la derecha.
pub fn screen_lateral(world_lateral: f32, attacking_dir: f32) -> f32 {
    -world_lateral * attacking_dir.signum()
}

/// Inversa de [`screen_lateral`]: de lo que se ve en pantalla al mundo.
pub fn world_lateral(screen_lateral: f32, attacking_dir: f32) -> f32 {
    -screen_lateral * attacking_dir.signum()
}

/// Palo elegido por el arquero, en texto, desde la vista de la cámara.
pub fn dive_label(dive_y: f32, attacking_dir: f32) -> &'static str {
    zone_label(zone_for_lateral(screen_lateral(dive_y, attacking_dir)))
}

/// Potencia de un remate cargado durante `hold` segundos.
pub fn power_from_hold(hold: f32) -> f32 {
    let fraction = (hold.max(0.0) / POWER_FULL_SECONDS).clamp(0.0, 1.0);
    POWER_MIN + (1.0 - POWER_MIN) * fraction
}

/// Estado de la jugada que consume el HUD, leído del motor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetPieceHud {
    pub kind: RestartKind,
    pub remaining: f32,
    pub total: f32,
    pub aim: Vec2,
    /// Potencia guardada por el motor (la última confirmada).
    pub power: f32,
    /// Palo elegido por el arquero humano (penal), -1..1.
    pub keeper_dive: Vec2,
    /// El humano en cancha (ranura 0) es el arquero del penal.
    pub human_is_keeper: bool,
    /// Hacia dónde ataca el equipo que ejecuta.
    pub attacking_dir: f32,
}

impl SetPieceHud {
    /// Lee la jugada en curso del motor. `None` si no hay pelota parada.
    pub fn from_engine(engine: &MatchEngine, human_team: Option<usize>) -> Option<SetPieceHud> {
        let kind = engine.set_piece_kind()?;
        let (_, aim, remaining) = engine.set_piece_state()?;
        let taking_team = engine.ball.owner.map(|owner| owner.team);
        let attacking_dir = taking_team
            .map(|team| engine.attacking_dir(team))
            .unwrap_or(1.0);
        let human_is_keeper = kind == RestartKind::Penalty
            && human_team.map(|team| taking_team != Some(team)).unwrap_or(false);
        // La ventana la fija el motor (configurable por partido); el saque
        // inicial conserva su ventana corta.
        let total = if kind == RestartKind::Kickoff {
            decision_seconds(kind)
        } else {
            engine.set_piece_decision_seconds()
        };
        Some(SetPieceHud {
            kind,
            remaining,
            total,
            aim,
            power: engine.set_piece_power().unwrap_or(0.6),
            keeper_dive: engine.set_piece_keeper_dive().unwrap_or(Vec2::ZERO),
            human_is_keeper,
            attacking_dir,
        })
    }

    /// Fracción restante para la barra del temporizador.
    pub fn timer_fraction(&self) -> f32 {
        timer_fraction(self.remaining, self.total)
    }

    /// Zona del arco resaltada: la estirada del arquero o el apuntado del
    /// pateador, siempre en coordenadas de pantalla.
    pub fn zone(&self) -> usize {
        let lateral = if self.human_is_keeper {
            self.keeper_dive.y
        } else {
            self.aim.y
        };
        zone_for_lateral(screen_lateral(lateral, self.attacking_dir))
    }

    /// Título del cartel: jugada y, si corresponde, rol del humano.
    pub fn title(&self) -> String {
        if self.human_is_keeper {
            format!("{} · ARQUERO", kind_label(self.kind))
        } else {
            kind_label(self.kind).to_string()
        }
    }
}

/// Evento del motor que mueve el marcador. Sirve para garantizar que todo
/// cambio de resultado tenga una escena visible (festejo o cartel del penal).
pub fn score_change(kind: &MatchEventKind) -> bool {
    matches!(
        kind,
        MatchEventKind::Goal { .. } | MatchEventKind::PenaltyGoal { .. }
    )
}

/// Resultado visible de un penal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PenaltyResultKind {
    Goal,
    Saved,
    Missed,
    Retake,
}

impl PenaltyResultKind {
    pub fn headline(self) -> &'static str {
        match self {
            PenaltyResultKind::Goal => "¡GOL DE PENAL!",
            PenaltyResultKind::Saved => "¡ATAJADA!",
            PenaltyResultKind::Missed => "PENAL ERRADO",
            PenaltyResultKind::Retake => "PENAL REPETIDO",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            PenaltyResultKind::Goal => "El penal entró: el marcador se mueve con la escena.",
            PenaltyResultKind::Saved => "El arquero lo atajó.",
            PenaltyResultKind::Missed => "El remate salió desviado o pegó en el palo.",
            PenaltyResultKind::Retake => "Invasión del área o arquero adelantado: va de nuevo.",
        }
    }

    /// Segundos que el cartel queda en pantalla.
    pub fn seconds(self) -> f32 {
        match self {
            PenaltyResultKind::Retake => 2.0,
            _ => 2.6,
        }
    }
}

/// Cartel coherente con lo que resolvió el motor (Ley 14).
pub fn penalty_result(outcome: PenaltyOutcome, scored: bool) -> PenaltyResultKind {
    match outcome {
        PenaltyOutcome::Goal => PenaltyResultKind::Goal,
        PenaltyOutcome::Retake => PenaltyResultKind::Retake,
        PenaltyOutcome::Miss if scored => PenaltyResultKind::Goal,
        PenaltyOutcome::Miss => PenaltyResultKind::Missed,
    }
}

/// Rectángulo `Rect` de `rb-core` a partir de esquina y tamaño.
pub fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::from_center_size(
        Vec2::new(x as f32 + w as f32 * 0.5, y as f32 + h as f32 * 0.5),
        Vec2::new(w as f32, h as f32),
    )
}

/// Elemento clickeable del HUD de pelota parada.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SetPieceHit {
    /// Zona del arco: apuntado del pateador o palo del arquero.
    Zone(usize),
    /// Barra de potencia: fracción clickeada, 0..1.
    Power(f32),
    /// Botón de remate.
    Shoot,
    /// Botón de pase.
    Pass,
}

/// Layout del panel de controles, compartido por el dibujo y el mouse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetPieceLayout {
    pub panel: Rect,
    pub goal: Rect,
    pub zones: [Rect; 3],
    pub power: Rect,
    pub shoot: Rect,
    pub pass: Rect,
}

impl SetPieceLayout {
    /// Rectángulo de la zona `zone` del arco.
    pub fn zone(&self, zone: usize) -> Rect {
        self.zones[zone.min(2)]
    }

    /// Hit-test del mouse: qué control cae en `(x, y)`.
    pub fn hit(&self, x: i32, y: i32) -> Option<SetPieceHit> {
        let point = Vec2::new(x as f32, y as f32);
        for (zone, rect) in self.zones.iter().enumerate() {
            if rect.contains(point) {
                return Some(SetPieceHit::Zone(zone));
            }
        }
        if self.power.width() > 0.0 && self.power.contains(point) {
            let fraction = ((x as f32 - self.power.center().x + self.power.width() * 0.5)
                / self.power.width())
            .clamp(0.0, 1.0);
            return Some(SetPieceHit::Power(fraction));
        }
        if self.shoot.width() > 0.0 && self.shoot.contains(point) {
            return Some(SetPieceHit::Shoot);
        }
        if self.pass.width() > 0.0 && self.pass.contains(point) {
            return Some(SetPieceHit::Pass);
        }
        None
    }
}

/// Layout del panel según el tamaño lógico de la pantalla y el rol del
/// humano. En modo arquero no hay potencia ni botones de confirmación.
pub fn layout(width: i32, height: i32, keeper: bool) -> SetPieceLayout {
    let panel_w = if keeper { 460 } else { 600 };
    let panel_h = if keeper { 138 } else { 158 };
    let panel_x = (width - panel_w) / 2;
    // Por encima de las líneas de ayuda del pie del HUD.
    let panel_y = height - panel_h - 92;
    let panel = rect(panel_x, panel_y, panel_w, panel_h);

    if keeper {
        let goal = rect(panel_x + (panel_w - 260) / 2, panel_y + 34, 260, 62);
        let zones = split_goal(goal);
        return SetPieceLayout {
            panel,
            goal,
            zones,
            power: rect(0, 0, 0, 0),
            shoot: rect(0, 0, 0, 0),
            pass: rect(0, 0, 0, 0),
        };
    }

    let goal = rect(panel_x + 18, panel_y + 38, 190, 64);
    let zones = split_goal(goal);
    let power_x = goal.center().x as i32 + goal.width() as i32 / 2 + 26;
    SetPieceLayout {
        panel,
        goal,
        zones,
        power: rect(power_x, panel_y + 52, 200, 16),
        shoot: rect(power_x, panel_y + 82, 96, 24),
        pass: rect(power_x + 108, panel_y + 82, 96, 24),
    }
}

/// Divide el arco en tres zonas iguales (izquierda, centro, derecha).
fn split_goal(goal: Rect) -> [Rect; 3] {
    let x = goal.center().x - goal.width() * 0.5;
    let y = goal.center().y - goal.height() * 0.5;
    let zone_w = goal.width() / 3.0;
    [
        rect(x as i32, y as i32, zone_w as i32, goal.height() as i32),
        rect((x + zone_w) as i32, y as i32, zone_w as i32, goal.height() as i32),
        rect((x + zone_w * 2.0) as i32, y as i32, zone_w as i32, goal.height() as i32),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{CompetitionRules, World};
    use rb_sim::PlayerInput;

    fn engine_for_setpiece() -> MatchEngine {
        let world = World::sample();
        let ids: Vec<rb_data::TeamId> = world.teams.keys().copied().collect();
        let config = rb_sim::MatchConfig {
            home: ids[0],
            away: ids[1],
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed: 11,
        };
        MatchEngine::new(&world, config)
    }

    fn wait_for_penalty(engine: &mut MatchEngine) {
        engine.begin_penalty(0);
        for _ in 0..600 {
            engine.step(1.0 / 60.0);
            if engine.set_piece_kind() == Some(RestartKind::Penalty) {
                return;
            }
        }
        panic!("el penal no se armó");
    }

    #[test]
    fn decision_windows_match_the_engine_ranges() {
        // La ventana por defecto del motor es 10 s (3 s en el saque inicial).
        assert_eq!(decision_seconds(RestartKind::Kickoff), 3.0);
        for kind in [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::FreeKick,
            RestartKind::Corner,
            RestartKind::Penalty,
        ] {
            assert_eq!(decision_seconds(kind), 10.0);
        }
        // Ningún reinicio queda sin ventana ni con una irreal.
        for kind in [
            RestartKind::Kickoff,
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            assert!(decision_seconds(kind) >= 3.0 && decision_seconds(kind) <= 10.0);
            assert!(!kind_label(kind).is_empty());
        }
    }

    #[test]
    fn timer_fraction_and_label_are_bounded() {
        assert_eq!(timer_fraction(8.0, 8.0), 1.0);
        assert_eq!(timer_fraction(4.0, 8.0), 0.5);
        assert_eq!(timer_fraction(-1.0, 8.0), 0.0);
        assert_eq!(timer_fraction(9.0, 8.0), 1.0);
        assert_eq!(timer_fraction(1.0, 0.0), 0.0);
        assert_eq!(timer_label(7.44), "7.4 s");
        assert_eq!(timer_label(-0.2), "0.0 s");
    }

    #[test]
    fn direction_accumulates_and_stays_unit() {
        let start = Vec2::new(1.0, 0.0);
        // Sin ejes no cambia.
        assert_eq!(step_direction(start, Vec2::ZERO, 0.2), start);
        // Empujar arriba gira la flecha y mantiene longitud 1.
        let mut aim = start;
        for _ in 0..30 {
            aim = step_direction(aim, Vec2::new(0.0, 1.0), 0.1);
            assert!((aim.length() - 1.0).abs() < 1e-4);
        }
        assert!(aim.y > 0.8, "termina apuntando arriba: {aim:?}");
        assert!(aim.x < 0.6, "deja de apuntar de frente: {aim:?}");
        // Empujar abajo lo devuelve.
        for _ in 0..60 {
            aim = step_direction(aim, Vec2::new(0.0, -1.0), 0.1);
        }
        assert!(aim.y < -0.5, "ahora apunta abajo: {aim:?}");
    }

    #[test]
    fn lateral_and_dive_step_with_limits() {
        assert!((step_lateral(0.0, 1.0, 0.5, LATERAL_SPEED) - 0.8).abs() < 1e-5);
        assert_eq!(step_lateral(0.9, 1.0, 1.0, LATERAL_SPEED), 1.0);
        assert_eq!(step_lateral(-0.9, -1.0, 1.0, LATERAL_SPEED), -1.0);
        assert_eq!(step_lateral(0.3, 0.0, 1.0, LATERAL_SPEED), 0.3);
        assert_eq!(step_lateral(0.0, 1.0, 0.0, LATERAL_SPEED), 0.0);
        // La estirada del arquero llega más rápido al palo.
        const { assert!(DIVE_SPEED > LATERAL_SPEED) };
    }

    #[test]
    fn keeper_axis_never_sends_a_dead_center() {
        // El motor ignora el movimiento nulo: el centro se manda al mínimo.
        assert_eq!(keeper_axis(0.0), 0.1);
        assert_eq!(keeper_axis(0.05), 0.1);
        assert_eq!(keeper_axis(-0.05), -0.1);
        assert_eq!(keeper_axis(0.6), 0.6);
        assert_eq!(keeper_axis(-1.0), -1.0);
        // Cualquier valor enviado supera el umbral del motor (> 0.01 de longitud).
        for dive in [-1.0, -0.5, -0.05, 0.0, 0.05, 0.5, 1.0] {
            assert!(keeper_axis(dive).powi(2) > 0.01);
        }
    }

    #[test]
    fn penalty_aim_keeps_forward_sign() {
        let right = penalty_aim(1.0, 0.5);
        assert!(right.x > 0.0 && right.y > 0.0);
        let left = penalty_aim(-1.0, -0.5);
        assert!(left.x < 0.0 && left.y < 0.0);
        // El centro queda sobre el eje del arco.
        assert_eq!(penalty_aim(1.0, 0.0), Vec2::new(1.0, 0.0));
    }

    #[test]
    fn zones_cover_the_goal_and_map_both_ways() {
        for zone in 0..3 {
            assert_eq!(zone_for_lateral(lateral_for_zone(zone)), zone);
            assert!(!zone_label(zone).is_empty());
        }
        assert_eq!(zone_for_lateral(-0.9), 0);
        assert_eq!(zone_for_lateral(0.0), 1);
        assert_eq!(zone_for_lateral(0.9), 2);
        // Los bordes exactos caen en el centro.
        assert_eq!(zone_for_lateral(-0.33), 1);
        assert_eq!(zone_for_lateral(0.33), 1);
    }

    #[test]
    fn screen_lateral_mirrors_by_attacking_direction() {
        // La cámara está detrás del pateador: +y del mundo se ve a la izquierda
        // cuando se ataca hacia la derecha.
        assert_eq!(screen_lateral(0.5, 1.0), -0.5);
        assert_eq!(screen_lateral(0.5, -1.0), 0.5);
        // Ida y vuelta entre pantalla y mundo.
        for dir in [1.0, -1.0] {
            assert_eq!(world_lateral(screen_lateral(0.7, dir), dir), 0.7);
            assert_eq!(screen_lateral(world_lateral(-0.4, dir), dir), -0.4);
        }
        // Etiquetas coherentes con lo que se ve en la cámara.
        assert_eq!(dive_label(0.9, 1.0), "Izquierda");
        assert_eq!(dive_label(0.9, -1.0), "Derecha");
        assert_eq!(dive_label(0.0, -1.0), "Centro");
    }

    #[test]
    fn power_grows_from_minimum_to_full() {
        assert!((power_from_hold(0.0) - POWER_MIN).abs() < 1e-5);
        assert!((power_from_hold(POWER_FULL_SECONDS) - 1.0).abs() < 1e-5);
        assert!((power_from_hold(10.0) - 1.0).abs() < 1e-5);
        let half = power_from_hold(POWER_FULL_SECONDS * 0.5);
        assert!(half > POWER_MIN && half < 1.0);
        assert!(power_label(0.624).contains("62"));
    }

    #[test]
    fn hud_reads_the_running_penalty_from_the_engine() {
        let mut engine = engine_for_setpiece();
        engine.set_human_team(Some(0));
        wait_for_penalty(&mut engine);
        let hud = SetPieceHud::from_engine(&engine, Some(0)).expect("penal en curso");
        assert_eq!(hud.kind, RestartKind::Penalty);
        assert_eq!(hud.total, engine.set_piece_decision_seconds());
        assert!(hud.remaining > 0.0 && hud.remaining <= hud.total);
        assert!(!hud.human_is_keeper, "el humano patea");
        assert!(hud.title().contains("PENAL"));
        assert!((hud.timer_fraction() - 1.0).abs() < 0.2);
    }

    #[test]
    fn hud_marks_the_human_keeper_and_his_dive() {
        let mut engine = engine_for_setpiece();
        engine.set_human_team(Some(1));
        wait_for_penalty(&mut engine);
        for _ in 0..30 {
            engine.apply_input(PlayerInput::move_towards(Vec2::new(0.0, 1.0)));
            engine.step(1.0 / 60.0);
        }
        let hud = SetPieceHud::from_engine(&engine, Some(1)).expect("penal en curso");
        assert!(hud.human_is_keeper);
        assert!(hud.keeper_dive.y > 0.9);
        assert!(hud.title().contains("ARQUERO"));
        // Con la estirada a un palo, la zona resaltada no es el centro.
        assert_ne!(hud.zone(), 1);
    }

    #[test]
    fn score_changes_are_only_goals() {
        use rb_data::TeamId;
        assert!(score_change(&MatchEventKind::Goal {
            team: TeamId(0),
            scorer: None,
            own_goal: false,
        }));
        assert!(score_change(&MatchEventKind::PenaltyGoal { team: TeamId(0) }));
        assert!(!score_change(&MatchEventKind::PenaltyMiss { team: TeamId(0) }));
        assert!(!score_change(&MatchEventKind::Save {
            team: TeamId(0),
            goalkeeper: rb_data::PlayerId(0),
        }));
        assert!(!score_change(&MatchEventKind::HalfTime));
    }

    #[test]
    fn penalty_results_follow_the_engine_outcome() {
        assert_eq!(
            penalty_result(PenaltyOutcome::Goal, true),
            PenaltyResultKind::Goal
        );
        assert_eq!(
            penalty_result(PenaltyOutcome::Miss, false),
            PenaltyResultKind::Missed
        );
        assert_eq!(
            penalty_result(PenaltyOutcome::Retake, false),
            PenaltyResultKind::Retake
        );
        // Un gol válido nunca se muestra como error.
        assert_eq!(
            penalty_result(PenaltyOutcome::Miss, true),
            PenaltyResultKind::Goal
        );
        for kind in [
            PenaltyResultKind::Goal,
            PenaltyResultKind::Saved,
            PenaltyResultKind::Missed,
            PenaltyResultKind::Retake,
        ] {
            assert!(!kind.headline().is_empty());
            assert!(!kind.detail().is_empty());
            assert!(kind.seconds() > 0.0);
        }
    }

    #[test]
    fn layout_has_ordered_zones_inside_the_goal() {
        let layout = layout(1280, 720, false);
        assert!(layout.panel.width() > 0.0);
        // El arco queda en la mitad izquierda del panel y la potencia a la derecha.
        assert!(layout.goal.center().x < layout.panel.center().x);
        assert!(layout.goal.center().x > layout.panel.center().x - 220.0);
        for zone in 0..3 {
            let rect = layout.zone(zone);
            assert!(rect.width() > 0.0 && rect.height() > 0.0);
            assert!(layout.goal.contains(rect.center()));
            assert_eq!(layout.hit(rect.center().x as i32, rect.center().y as i32), Some(SetPieceHit::Zone(zone)));
        }
        // Las zonas no se solapan, están ordenadas de izquierda a derecha y
        // cubren el arco completo.
        assert!(layout.zones[0].center().x < layout.zones[1].center().x);
        assert!(layout.zones[1].center().x < layout.zones[2].center().x);
        assert!(!layout.zones[0].contains(layout.zones[1].center()));
        let covered: f32 = layout.zones.iter().map(|zone| zone.width()).sum();
        assert!((covered - layout.goal.width()).abs() < 2.0);
    }

    #[test]
    fn layout_power_and_buttons_hit_test() {
        let layout = layout(1280, 720, false);
        let power = layout.power;
        match layout.hit(power.center().x as i32, power.center().y as i32) {
            Some(SetPieceHit::Power(fraction)) => {
                assert!((fraction - 0.5).abs() < 0.06)
            }
            other => panic!("se esperaba la barra de potencia: {other:?}"),
        }
        // Extremos de la barra.
        match layout.hit(power.center().x as i32 - power.width() as i32 / 2 + 1, power.center().y as i32) {
            Some(SetPieceHit::Power(fraction)) => assert!(fraction < 0.05),
            other => panic!("se esperaba potencia mínima: {other:?}"),
        }
        assert_eq!(
            layout.hit(layout.shoot.center().x as i32, layout.shoot.center().y as i32),
            Some(SetPieceHit::Shoot)
        );
        assert_eq!(
            layout.hit(layout.pass.center().x as i32, layout.pass.center().y as i32),
            Some(SetPieceHit::Pass)
        );
        // Fuera del panel no hay control.
        assert_eq!(layout.hit(2, 2), None);
        // La barra de potencia y los botones no se pisan con el arco.
        assert!(!layout.goal.contains(layout.power.center()));
        assert!(!layout.goal.contains(layout.shoot.center()));
        assert!(!layout.goal.contains(layout.pass.center()));
    }

    #[test]
    fn keeper_layout_has_no_power_or_confirm_buttons() {
        let keeper_layout = layout(1280, 720, true);
        assert_eq!(keeper_layout.power.width(), 0.0);
        assert_eq!(keeper_layout.shoot.width(), 0.0);
        assert_eq!(keeper_layout.pass.width(), 0.0);
        assert!(keeper_layout
            .hit(keeper_layout.goal.center().x as i32, keeper_layout.goal.center().y as i32)
            .is_some());
        // El arco es más ancho que en el modo pateador: el arquero apunta el palo.
        assert!(keeper_layout.goal.width() > layout(1280, 720, false).goal.width());
    }

    #[test]
    fn layout_scales_with_the_framebuffer() {
        for (width, height) in [(640, 360), (1280, 720), (1920, 1080)] {
            let layout = layout(width, height, false);
            assert!(layout.panel.center().x > width as f32 * 0.45);
            assert!(layout.panel.center().x < width as f32 * 0.55);
            assert!(layout.panel.center().y < height as f32);
            assert!(layout.panel.center().y > height as f32 * 0.5);
        }
    }
}
