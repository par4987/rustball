//! HUD de pelota parada estilo PES: lo esencial grande y el resto mínimo.
//!
//! El motor (`rb-sim`) resuelve la jugada y es la única fuente de verdad de la
//! pelota parada: qué acciones ofrece ([`MatchEngine::set_piece_options`]), cuál
//! recomienda, qué potencia carga cada una y hacia dónde apunta la mira. Acá
//! sólo se arma la *vista* de esa jugada y se dibuja:
//!
//! - sobre la cancha: la mira con su retícula y los destinos con nombre corto;
//! - en el panel inferior: el temporizador (uno solo, grande), la potencia y
//!   una fila de opciones con su tecla.
//!
//! Todo lo que decide qué mostrar es una función pura sobre datos del motor: se
//! puede testear sin abrir ventana y las capturas de QA usan el mismo camino
//! que el partido.

use rb_core::math::{Rect, Vec2};
use rb_render::{text, Camera, Color, Framebuffer};
use rb_sim::geometry::PitchGeometry;
use rb_sim::{MatchEngine, RestartKind, SetPieceAction, SetPieceOption};

use crate::controls::ControlProfile;

// ---------------------------------------------------------------------------
// Paleta del panel
// ---------------------------------------------------------------------------

const PANEL_BG: Color = Color::rgb(7, 13, 19);
const PANEL_EDGE: Color = Color::rgb(72, 112, 134);
const PANEL_INNER: Color = Color::rgb(16, 26, 34);
const MUTED: Color = Color::rgb(168, 190, 202);
const SOFT: Color = Color::rgb(220, 232, 238);
const AIM: Color = Color::rgb(255, 220, 60);
const POWER_LOW: Color = Color::rgb(255, 150, 40);
const POWER_HIGH: Color = Color::rgb(255, 236, 96);
const KEEPER: Color = Color::rgb(84, 196, 255);
const TARGET: Color = Color::rgb(92, 210, 150);
const TARGET_ACTIVE: Color = Color::rgb(255, 220, 60);
const CARD: Color = Color::rgb(18, 30, 40);

// ---------------------------------------------------------------------------
// Vista de la jugada
// ---------------------------------------------------------------------------

/// Rol del humano en la jugada: patea (o saca) o, en un penal, ataja.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetPieceRoleView {
    Shooter,
    Keeper,
}

/// Destino al que se puede apuntar: compañero en el área, zona del arco o
/// palo del arquero.
#[derive(Debug, Clone, PartialEq)]
pub struct SetPieceTargetHint {
    /// Rótulo corto ("Primer palo", "Izquierda", "#9 Pérez").
    pub label: String,
    /// Detalle secundario ("a 12 m", "Pérez · 1.82").
    pub detail: String,
    /// Punto del mundo al que apunta (arco, posición del compañero).
    pub world: Vec2,
    /// Offset lateral del arco (-1..1 mundo) para el penal y la estirada.
    pub lateral: Option<f32>,
}

/// Dispositivos que el humano tiene conectados en esta partida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetPieceDevices {
    pub keyboard: bool,
    pub gamepad: bool,
    pub mouse: bool,
}

impl SetPieceDevices {
    pub const ALL: SetPieceDevices = SetPieceDevices {
        keyboard: true,
        gamepad: true,
        mouse: true,
    };

    /// Todos los dispositivos que la PC puede ofrecer (capturas de QA).
    pub fn all() -> Self {
        Self::ALL
    }

    /// Sólo teclado y mouse (sin pad conectado).
    pub fn keyboard_and_mouse() -> Self {
        SetPieceDevices {
            keyboard: true,
            gamepad: false,
            mouse: true,
        }
    }

    /// Dispositivos realmente activos en la configuración multijugador.
    pub fn from_setup(setup: &rb_ui::MultiplayerSetup) -> Self {
        let slots = setup.active_slots();
        SetPieceDevices {
            keyboard: slots.iter().any(|(_, device)| device.is_keyboard()),
            gamepad: slots
                .iter()
                .any(|(_, device)| device.gamepad_index().is_some()),
            // El mouse siempre está disponible en la ventana.
            mouse: true,
        }
    }

    /// Tecla (o botón) que se muestra en el chip de una opción: la del
    /// dispositivo que el humano tiene en la mano.
    pub fn option_key_label(self, profile: ControlProfile, action: SetPieceAction) -> &'static str {
        if self.keyboard || !self.gamepad {
            profile.set_piece_key_label(action)
        } else {
            profile.set_piece_pad_label(action)
        }
    }
}

impl Default for SetPieceDevices {
    fn default() -> Self {
        Self::keyboard_and_mouse()
    }
}

/// Todo lo que el panel necesita mostrar de la pelota parada en curso.
#[derive(Debug, Clone)]
pub struct SetPieceView {
    pub kind: RestartKind,
    pub role: SetPieceRoleView,
    /// Título corto de la jugada ("CÓRNER").
    pub title: &'static str,
    /// Quién ejecuta ("#10 GÓMEZ").
    pub taker: String,
    /// Equipo y ranura humana que ejecuta ("LOCAL · P1").
    pub taker_detail: String,
    /// Habilidad que se le mide al ejecutor y su puntaje ("pase", 88).
    pub taker_skill: Option<(&'static str, u8)>,
    /// Arquero rival en un penal.
    pub rival_keeper: Option<String>,
    pub remaining: f32,
    pub total: f32,
    /// Dirección de apuntado actual del motor (longitud <= 1).
    pub aim: Vec2,
    /// Punto del mundo al que apunta la mira.
    pub aim_target: Vec2,
    /// Potencia efectiva que se muestra (cargada o confirmada).
    pub power: f32,
    /// Altura buscada del remate: -1 rasa, 0 automática, 1 alta.
    pub height: f32,
    /// Se está cargando una acción en este instante.
    pub charging: bool,
    /// La potencia cambia algo en esta jugada.
    pub power_matters: bool,
    /// Zona del arco resaltada (0 izquierda, 1 centro, 2 derecha).
    pub zone: usize,
    pub zone_label: &'static str,
    /// Palo elegido por el arquero humano (-1..1), si corresponde.
    pub keeper_dive: Vec2,
    /// Acciones del motor: disponibilidad, recomendación y tecla de pad.
    pub options: Vec<SetPieceOption>,
    pub targets: Vec<SetPieceTargetHint>,
    /// El humano que ejecuta puede cambiar de ejecutor.
    pub taker_can_change: bool,
    pub devices: SetPieceDevices,
    /// Distancia del balón al arco que se ataca (m).
    pub distance_to_goal: f32,
    /// Posición del balón en el mundo.
    pub ball: Vec2,
    /// Hacia dónde ataca el equipo que ejecuta.
    pub attacking_dir: f32,
    /// Cancha efectiva del partido: la mira y los marcadores se ubican en ella.
    pub pitch: PitchGeometry,
}

impl SetPieceView {
    /// Arma la vista desde el motor. `None` si no hay pelota parada humana.
    pub fn from_engine(
        engine: &MatchEngine,
        human_team: Option<usize>,
        charge: f32,
        devices: SetPieceDevices,
    ) -> Option<SetPieceView> {
        let hud = rb_ui::SetPieceHud::from_engine(engine, human_team)?;
        let owner = engine.ball.owner?;
        let team = owner.team;
        let taker_player = engine.teams[team].players.get(owner.player)?;
        // El motor calcula el destino desde el ejecutor (`players[taker].pos`),
        // que espera 0,9 m detrás del balón salvo en el lateral.
        let taker_pos = taker_player.pos;
        let attacking_dir = engine.attacking_dir(team);
        let goal = attacking_goal_in(attacking_dir, engine.pitch);
        let ball = engine.ball.pos;
        let distance_to_goal = ball.distance(goal);
        let role = if hud.human_is_keeper {
            SetPieceRoleView::Keeper
        } else {
            SetPieceRoleView::Shooter
        };
        let power = if charge > 0.0 { charge } else { hud.power };
        let aim = hud.aim;
        // Las opciones las decide el motor: la app no rearma la lista.
        let options: Vec<SetPieceOption> = if role == SetPieceRoleView::Keeper {
            Vec::new()
        } else {
            engine.set_piece_options()
        };
        let focus = focus_action(&options);
        let taker_slots = engine.human_slots_for_team(team);
        let taker_slot = taker_slots
            .iter()
            .copied()
            .find(|slot| engine.controlled_index_slot(*slot) == Some(owner.player));
        let slot_label = taker_slot
            .map(|slot| format!(" · P{}", slot + 1))
            .unwrap_or_default();
        let team_label = engine.teams[team].short_name.clone();
        let rival_keeper = if hud.kind == RestartKind::Penalty {
            let keeper_team = 1 - team;
            engine.teams[keeper_team].goalkeeper_index().map(|index| {
                let keeper = &engine.teams[keeper_team].players[index];
                let mut line = format!(
                    "#{} {} · {}",
                    keeper.number, keeper.short_name, engine.teams[keeper_team].short_name
                );
                if hud.human_is_keeper {
                    let slot = engine
                        .human_slots_for_team(keeper_team)
                        .iter()
                        .copied()
                        .find(|slot| engine.controlled_index_slot(*slot) == Some(index));
                    if let Some(slot) = slot {
                        line.push_str(&format!(" · P{}", slot + 1));
                    }
                }
                line
            })
        } else {
            None
        };
        let taker_detail = if taker_slots.len() > 1 && taker_slot.is_some() {
            format!("{team_label}{slot_label} · {} humanos", taker_slots.len())
        } else {
            format!("{team_label}{slot_label}")
        };
        let taker_skill = if role == SetPieceRoleView::Keeper {
            None
        } else {
            engine
                .set_piece_taker()
                .map(|taker| (taker.skill.label(), taker.rating))
        };
        let targets = targets_for(engine, team, owner.player, &hud, goal);
        let mut aim_target =
            aim_target_in(hud.kind, focus, taker_pos, aim, power, attacking_dir, engine.pitch);
        // El pase no sigue la dirección del stick: el motor elige al compañero.
        // La mira muestra a cuál iría (el mejor alineado con el apuntado).
        if matches!(
            focus,
            Some(SetPieceAction::Pass) | Some(SetPieceAction::ShortKick)
        ) {
            if let Some(target) = pass_aim_target(ball, aim, &targets) {
                aim_target = target;
            }
        }
        let power_matters = power_matters(
            hud.kind,
            &options,
            taker_pos,
            aim,
            attacking_dir,
            engine.pitch,
            role,
        );
        Some(SetPieceView {
            pitch: engine.pitch,
            kind: hud.kind,
            role,
            title: rb_ui::kind_label(hud.kind),
            taker: format!("#{} {}", taker_player.number, taker_player.short_name),
            taker_detail,
            taker_skill,
            rival_keeper,
            remaining: hud.remaining,
            total: hud.total,
            aim,
            aim_target,
            power,
            height: engine.set_piece_height().unwrap_or(0.0),
            charging: charge > 0.0,
            power_matters,
            zone: hud.zone(),
            zone_label: rb_ui::zone_label(hud.zone()),
            keeper_dive: hud.keeper_dive,
            options,
            targets,
            taker_can_change: role == SetPieceRoleView::Shooter
                && engine.set_piece_taker_slot().is_some(),
            devices,
            distance_to_goal,
            ball,
            attacking_dir,
        })
    }

    /// Fracción de tiempo que queda de la ventana de decisión.
    pub fn timer_fraction(&self) -> f32 {
        rb_ui::timer_fraction(self.remaining, self.total)
    }

    /// Texto del temporizador con décimas ("6.4 s"). Es el único número de
    /// tiempo del panel: no hay una segunda barra que repita el valor.
    pub fn timer_label(&self) -> String {
        rb_ui::timer_label(self.remaining)
    }

    /// Opción del motor para una acción (con su disponibilidad y recomendación).
    pub fn option(&self, action: SetPieceAction) -> Option<&SetPieceOption> {
        self.options.iter().find(|option| option.action == action)
    }

    /// Si la acción se puede ejecutar en esta jugada.
    pub fn action_enabled(&self, action: SetPieceAction) -> bool {
        self.option(action).map(|option| option.available).unwrap_or(false)
    }

    /// Si mantener la tecla de la opción carga potencia (en vez de ejecutar al
    /// tocarla). Sale del motor: remates y envíos cuya geometría depende de la
    /// potencia se cargan; los demás se ejecutan en el acto.
    pub fn option_charges_power(&self, option: &SetPieceOption) -> bool {
        let pass_like = matches!(
            option.action,
            SetPieceAction::Pass | SetPieceAction::ShortKick
        );
        let geometry_uses_power = geometry_power_delta(
            self.kind,
            Some(option.action),
            self.ball,
            self.aim,
            self.attacking_dir,
            self.pitch,
        ) > 0.5;
        option.power_chargeable || (!pass_like && geometry_uses_power)
    }

    /// Potencia en porcentaje ("Potencia 62%").
    pub fn power_label(&self) -> String {
        rb_ui::power_label(self.power)
    }

    /// Altura buscada del remate en palabras: "RASA", "MEDIA" o "ALTA".
    pub fn height_label(&self) -> &'static str {
        if self.height < -0.35 {
            "RASA"
        } else if self.height > 0.35 {
            "ALTA"
        } else {
            "MEDIA"
        }
    }

    /// Si esta jugada ofrece remate al arco (donde la altura tiene efecto).
    pub fn has_shot(&self) -> bool {
        self.option(SetPieceAction::Shot).is_some()
    }

    /// Ángulo de la mira respecto de la dirección de ataque, en grados
    /// (-180..180). Positivo = hacia un lado del arco, negativo = al otro.
    pub fn aim_offset_degrees(&self) -> f32 {
        let forward = Vec2::new(self.attacking_dir, 0.0).normalized_or(Vec2::X);
        let mut diff = (self.aim.angle() - forward.angle()).to_degrees();
        while diff > 180.0 {
            diff -= 360.0;
        }
        while diff < -180.0 {
            diff += 360.0;
        }
        diff
    }

    /// Posición de la mira dentro del arco, 0 = palo izquierdo en pantalla,
    /// 1 = palo derecho, según el apuntado del pateador o el palo del arquero.
    ///
    /// Usa el mismo mapeo de pantalla que la zona resaltada
    /// ([`rb_ui::setpiece::screen_lateral`]): la retícula y la zona iluminada
    /// del panel no pueden contradecirse.
    pub fn aim_marker_fraction(&self) -> f32 {
        let lateral = if self.role == SetPieceRoleView::Keeper {
            self.keeper_dive.y
        } else {
            self.aim.y
        };
        let screen = rb_ui::setpiece::screen_lateral(lateral.clamp(-1.0, 1.0), self.attacking_dir);
        ((screen + 1.0) * 0.5).clamp(0.0, 1.0)
    }

    /// Destino más cercano a la mira actual (el que se resalta).
    pub fn nearest_target(&self) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (index, target) in self.targets.iter().enumerate() {
            let score = match target.lateral {
                Some(lateral) => {
                    if self.role == SetPieceRoleView::Keeper {
                        (lateral - self.keeper_dive.y).abs()
                    } else {
                        (lateral - self.aim.y).abs()
                    }
                }
                None => target.world.distance(self.aim_target),
            };
            if best.map(|(_, value)| score < value).unwrap_or(true) {
                best = Some((index, score));
            }
        }
        best.map(|(index, _)| index)
    }

}

/// La opción que manda la mira: la recomendada por el motor, si no la primera
/// disponible y, si no, la primera.
fn focus_action(options: &[SetPieceOption]) -> Option<SetPieceAction> {
    options
        .iter()
        .find(|option| option.available && option.highlighted)
        .or_else(|| options.iter().find(|option| option.available))
        .or_else(|| options.first())
        .map(|option| option.action)
}

/// Punto del arco que se ataca.
#[cfg_attr(not(test), allow(dead_code))] // atajo de tests y capturas
pub fn attacking_goal(attacking_dir: f32) -> Vec2 {
    attacking_goal_in(attacking_dir, PitchGeometry::STANDARD)
}

/// Igual que [`attacking_goal`] sobre la cancha efectiva `pitch`.
pub fn attacking_goal_in(attacking_dir: f32, pitch: PitchGeometry) -> Vec2 {
    if attacking_dir >= 0.0 {
        Vec2::new(pitch.length, pitch.width / 2.0)
    } else {
        Vec2::new(0.0, pitch.width / 2.0)
    }
}

/// Semiancho de la boca del arco que usa el motor al apuntar un remate.
///
/// `shoot_aimed_kind` (rb-sim `engine.rs`) calcula
/// `aim_y = goal.y + aim_offset * (goal_width / 2 - 0.25) * aim_scale`: ése es
/// el desplazamiento máximo de la mira, apenas adentro de los palos.
pub fn goal_aim_span(pitch: PitchGeometry) -> f32 {
    (pitch.goal_width / 2.0 - 0.25).max(0.1)
}

/// Punto al que apunta la mira, según la geometría que usa el motor.
#[cfg_attr(not(test), allow(dead_code))] // atajo de tests y capturas
pub fn aim_target(
    kind: RestartKind,
    action: Option<SetPieceAction>,
    ball: Vec2,
    aim: Vec2,
    power: f32,
    attacking_dir: f32,
) -> Vec2 {
    aim_target_in(
        kind,
        action,
        ball,
        aim,
        power,
        attacking_dir,
        PitchGeometry::STANDARD,
    )
}

/// Igual que [`aim_target`] sobre la cancha efectiva `pitch`.
///
/// Cada rama reproduce la geometría de `take_set_piece_inner` del motor:
///
/// - lateral: `pos + aim * (12 + power * 18)` (`engine.rs`);
/// - saque de arco: `pos + aim * (35 + power * 35)`;
/// - córner: `(6 | largo - 6, centro ± aim.y * 7)` acotado al campo;
/// - tiro libre: remate a la boca del arco (`goal_width / 2 - 0.25`) o centro
///   `(12 | largo - 12, centro ± aim.y * 8)`;
/// - penal: boca del arco, la misma que el remate.
///
/// `ball` es el punto de partida del envío: la vista le pasa la posición del
/// ejecutor, que es la que usa el motor (`players[taker].pos`), no el balón.
/// `aim` se usa tal cual la manda el motor (ya viene acotada a longitud 1).
pub fn aim_target_in(
    kind: RestartKind,
    action: Option<SetPieceAction>,
    ball: Vec2,
    aim: Vec2,
    power: f32,
    attacking_dir: f32,
    pitch: PitchGeometry,
) -> Vec2 {
    let goal = attacking_goal_in(attacking_dir, pitch);
    let power = power.clamp(0.0, 1.0);
    let lateral = aim.y.clamp(-1.0, 1.0);
    let side_x = |near: f32| {
        if attacking_dir >= 0.0 {
            pitch.length - near
        } else {
            near
        }
    };
    match kind {
        // Ley 15: lateral con las manos, alcance según la potencia.
        RestartKind::ThrowIn => clamp_to_pitch_in(ball + aim * (12.0 + power * 18.0), pitch),
        // Despeje del arquero: mismo alcance largo del motor.
        RestartKind::GoalKick => clamp_to_pitch_in(ball + aim * (35.0 + power * 35.0), pitch),
        // Centro al área chica: la mira elige la zona.
        RestartKind::Corner => Vec2::new(
            side_x(6.0),
            (pitch.width / 2.0 + lateral * 7.0).clamp(8.0, (pitch.width - 8.0).max(8.0)),
        ),
        RestartKind::FreeKick => {
            // Sin acción explícita el motor remata cerca y centra lejos.
            let action = action.or(if ball.distance(goal) < 32.0 {
                Some(SetPieceAction::Shot)
            } else {
                Some(SetPieceAction::Cross)
            });
            if action == Some(SetPieceAction::Shot) {
                Vec2::new(goal.x, goal.y + lateral * goal_aim_span(pitch))
            } else {
                Vec2::new(
                    side_x(12.0),
                    (pitch.width / 2.0 + lateral * 8.0)
                        .clamp(8.0, (pitch.width - 8.0).max(8.0)),
                )
            }
        }
        // Penal: el remate apunta a la boca del arco.
        RestartKind::Penalty => Vec2::new(goal.x, goal.y + lateral * goal_aim_span(pitch)),
        // Saque inicial: no pasa por `take_set_piece`; la flecha muestra la
        // dirección de juego unos metros adelante.
        RestartKind::Kickoff => clamp_to_pitch_in(ball + aim * 20.0, pitch),
    }
}

fn clamp_to_pitch_in(point: Vec2, pitch: PitchGeometry) -> Vec2 {
    Vec2::new(
        point.x.clamp(0.0, pitch.length),
        point.y.clamp(0.0, pitch.width),
    )
}

/// Cuánto cambia el destino de la jugada entre potencia mínima y máxima.
///
/// Es la pregunta "¿la potencia mueve la mira?" medida sobre la misma geometría
/// del motor, no una tabla paralela de qué jugada usa potencia.
fn geometry_power_delta(
    kind: RestartKind,
    action: Option<SetPieceAction>,
    ball: Vec2,
    aim: Vec2,
    attacking_dir: f32,
    pitch: PitchGeometry,
) -> f32 {
    let low = aim_target_in(kind, action, ball, aim, 0.15, attacking_dir, pitch);
    let high = aim_target_in(kind, action, ball, aim, 1.0, attacking_dir, pitch);
    low.distance(high)
}

/// Si la potencia cambia algo en esta jugada: alguna opción del motor la declara
/// cobrable o la geometría de la mira se mueve con ella.
pub fn power_matters(
    kind: RestartKind,
    options: &[SetPieceOption],
    ball: Vec2,
    aim: Vec2,
    attacking_dir: f32,
    pitch: PitchGeometry,
    role: SetPieceRoleView,
) -> bool {
    if role == SetPieceRoleView::Keeper {
        return false;
    }
    options.iter().any(|option| option.power_chargeable)
        || geometry_power_delta(
            kind,
            focus_action(options),
            ball,
            aim,
            attacking_dir,
            pitch,
        ) > 0.5
}

/// Compañero al que apuntaría el pase: el más alineado con la dirección de la
/// mira. `None` si no hay ninguno adelante.
fn pass_aim_target(ball: Vec2, aim: Vec2, targets: &[SetPieceTargetHint]) -> Option<Vec2> {
    let direction = aim.normalized_or(Vec2::X);
    targets
        .iter()
        .filter(|target| target.lateral.is_none())
        .map(|target| {
            let toward = (target.world - ball).normalized_or(Vec2::X);
            (target.world, toward.dot(direction))
        })
        .filter(|(_, score)| *score > 0.2)
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(world, _)| world)
}

/// Destinos disponibles: compañeros en el área, zonas del arco o palos.
fn targets_for(
    engine: &MatchEngine,
    team: usize,
    taker: usize,
    hud: &rb_ui::SetPieceHud,
    goal: Vec2,
) -> Vec<SetPieceTargetHint> {
    let attacking_dir = hud.attacking_dir;
    let pitch = engine.pitch;
    if hud.kind == RestartKind::Penalty {
        let span = goal_aim_span(pitch);
        let zone_hint = |zone: usize| {
            let screen = rb_ui::setpiece::lateral_for_zone(zone);
            let lateral = rb_ui::world_lateral(screen, attacking_dir);
            SetPieceTargetHint {
                // Nombre corto: se dibuja junto al marcador del arco.
                label: ["IZQ", "CENTRO", "DER"][zone.min(2)].to_string(),
                detail: if hud.human_is_keeper {
                    "estirada".to_string()
                } else {
                    "palo".to_string()
                },
                world: Vec2::new(goal.x, pitch.width / 2.0 + lateral * span),
                lateral: Some(lateral),
            }
        };
        return (0..3).map(zone_hint).collect();
    }

    let mut hints = Vec::new();
    if hud.kind == RestartKind::Corner {
        for assignment in engine.corner_assignments(team) {
            if assignment.player == taker {
                continue;
            }
            if matches!(
                assignment.role,
                rb_sim::SetPieceRole::Taker | rb_sim::SetPieceRole::StayBack
            ) {
                continue;
            }
            let player = &engine.teams[team].players[assignment.player];
            hints.push(SetPieceTargetHint {
                label: format!("#{} {}", player.number, player.short_name),
                detail: assignment.role.label().to_string(),
                world: assignment.spot,
                lateral: None,
            });
        }
        hints.sort_by(|a, b| {
            a.world
                .distance(goal)
                .partial_cmp(&b.world.distance(goal))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hints.truncate(4);
        if !hints.is_empty() {
            return hints;
        }
    }

    let reference = if hud.kind == RestartKind::ThrowIn {
        engine.ball.pos
    } else {
        goal
    };
    let mut mates: Vec<(usize, f32)> = engine.teams[team]
        .players
        .iter()
        .enumerate()
        .filter(|(index, player)| {
            *index != taker && player.on_pitch && !player.sent_off && !player.is_goalkeeper()
        })
        .map(|(index, player)| (index, player.pos.distance(reference)))
        .collect();
    mates.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    for (index, distance) in mates.into_iter().take(4) {
        let player = &engine.teams[team].players[index];
        hints.push(SetPieceTargetHint {
            label: format!("#{} {}", player.number, player.short_name),
            detail: format!("a {distance:.0} m"),
            world: player.pos,
            lateral: None,
        });
    }
    hints
}

// ---------------------------------------------------------------------------
// Layout del panel (compartido por el dibujo y el hit-testing del mouse)
// ---------------------------------------------------------------------------

/// Control del panel que cae bajo el mouse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SetPieceHit {
    /// Tira del arco: apuntado del pateador o palo del arquero.
    Zone(usize),
    /// Barra de potencia: fracción clickeada, 0..1.
    Power(f32),
    /// Botón de acción (la acción del motor que representa).
    Action(SetPieceAction),
}

/// Posiciones del panel para un tamaño de pantalla dado.
///
/// Es una sola franja abajo: título y ejecutor chicos, el temporizador grande a
/// la derecha, la tira del arco y la potencia al medio y una fila de opciones.
#[derive(Debug, Clone, PartialEq)]
pub struct SetPieceLayout {
    pub scale: f32,
    pub panel: Rect,
    pub title: Rect,
    /// El único temporizador del panel.
    pub timer: Rect,
    pub taker: Rect,
    /// Tira del arco (tres zonas clickeables).
    pub aim: Rect,
    pub zones: [Rect; 3],
    /// Barra de potencia (vacía si la jugada no usa potencia).
    pub power: Rect,
    pub options: Vec<(SetPieceAction, Rect)>,
}

impl SetPieceLayout {
    /// Rectángulo de la zona `zone` del arco.
    pub fn zone(&self, zone: usize) -> Rect {
        self.zones[zone.min(2)]
    }

    /// Hit-test del mouse: qué control cae en `(x, y)`.
    pub fn hit(&self, x: i32, y: i32) -> Option<SetPieceHit> {
        let point = Vec2::new(x as f32, y as f32);
        for (action, rect) in &self.options {
            if rect.contains(point) {
                return Some(SetPieceHit::Action(*action));
            }
        }
        if self.power.width() > 0.0 && self.power.contains(point) {
            let fraction = ((point.x - self.power.min.x) / self.power.width()).clamp(0.0, 1.0);
            return Some(SetPieceHit::Power(fraction));
        }
        for (zone, rect) in self.zones.iter().enumerate() {
            if rect.contains(point) {
                return Some(SetPieceHit::Zone(zone));
            }
        }
        None
    }

    /// Todos los rectángulos visibles del panel (para las pruebas de solape).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn controls(&self) -> Vec<Rect> {
        let mut rects = vec![self.title, self.timer, self.taker, self.aim];
        if self.power.width() > 0.0 {
            rects.push(self.power);
        }
        rects.extend(self.options.iter().map(|(_, rect)| *rect));
        rects
    }
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::from_center_size(
        Vec2::new(x as f32 + w as f32 * 0.5, y as f32 + h as f32 * 0.5),
        Vec2::new(w.max(1) as f32, h.max(1) as f32),
    )
}

/// Rectángulo vacío para controles que no aplican (p. ej. potencia del arquero).
fn empty_rect() -> Rect {
    Rect::new(Vec2::ZERO, Vec2::ZERO)
}

/// Escala del panel respecto del diseño base (1280x720).
pub fn ui_scale(width: i32, height: i32) -> f32 {
    (width as f32 / 1280.0)
        .min(height as f32 / 720.0)
        .clamp(0.5, 1.6)
}

/// Calcula el panel para la pantalla actual.
///
/// `options` son las acciones que ofrece el motor; `power_matters` decide si la
/// barra de potencia ocupa su renglón o si en su lugar se dice que manda la
/// mira.
pub fn layout(
    width: i32,
    height: i32,
    keeper: bool,
    options: &[SetPieceAction],
    power_matters: bool,
) -> SetPieceLayout {
    let scale = ui_scale(width, height);
    let p = |value: i32| ((value as f32) * scale).round() as i32;

    let panel_w = p(720).min(width - p(24)).max(p(420)).min(width);
    let panel_h = if keeper { p(96) } else { p(114) };
    let panel_x = (width - panel_w) / 2;
    // Deja libre la línea de ayuda del pie del HUD, fuera del panel.
    let panel_y = (height - panel_h - p(26).max(26)).max(0);
    let panel = rect(panel_x, panel_y, panel_w, panel_h);

    let pad = p(12);
    let inner_x = panel_x + pad;
    let inner_w = panel_w - pad * 2;

    let timer_scale = if scale >= 0.75 { 3 } else { 2 };
    let timer_w = text::text_width("00.0 s", timer_scale).min(inner_w / 2);
    let timer = rect(
        panel_x + panel_w - pad - timer_w,
        panel_y + p(2),
        timer_w,
        text::text_height(timer_scale),
    );
    let title = rect(
        inner_x,
        panel_y + p(8),
        (inner_w - timer_w - p(8)).max(p(40)),
        text::text_height(1),
    );
    let taker = rect(
        inner_x,
        panel_y + p(24),
        (inner_w - timer_w - p(8)).max(p(40)),
        text::text_height(1),
    );

    let aim_y = panel_y + p(38);
    let aim_w = if keeper { p(300) } else { p(190) };
    let aim = rect(inner_x, aim_y, aim_w, p(16));
    let zones = split_goal(aim);

    let power_x = inner_x + aim_w + p(14);
    let power_w = (inner_x + inner_w) - power_x;
    let power = if power_matters && !keeper && power_w > p(40) {
        rect(power_x, aim_y + p(4), power_w, p(12))
    } else {
        empty_rect()
    };

    let options_y = panel_y + p(84);
    let option_h = p(22);
    let mut option_rects = Vec::new();
    if !options.is_empty() {
        let count = options.len() as i32;
        let gap = p(8);
        let each = ((inner_w - gap * (count - 1)) / count).max(p(30));
        for index in 0..count {
            option_rects.push((
                options[index as usize],
                rect(
                    inner_x + index * (each + gap),
                    options_y,
                    each,
                    option_h,
                ),
            ));
        }
    }

    SetPieceLayout {
        scale,
        panel,
        title,
        timer,
        taker,
        aim,
        zones,
        power,
        options: option_rects,
    }
}

fn split_goal(goal: Rect) -> [Rect; 3] {
    // Cortes enteros exactos: las tres zonas cubren el ancho completo sin
    // perder píxeles por truncamiento.
    let (x, y) = (goal.min.x as i32, goal.min.y as i32);
    let (w, h) = (goal.width() as i32, goal.height() as i32);
    let first = w / 3;
    let second = (w * 2) / 3;
    [
        rect(x, y, first, h),
        rect(x + first, y, second - first, h),
        rect(x + second, y, w - second, h),
    ]
}

// ---------------------------------------------------------------------------
// Dibujo del panel
// ---------------------------------------------------------------------------

/// Dibuja el panel completo de la pelota parada.
///
/// Devuelve el destino resaltado (el más cercano a la mira) para que el
/// overlay sobre la cancha marque el mismo.
pub fn draw(
    fb: &mut Framebuffer,
    view: &SetPieceView,
    layout: &SetPieceLayout,
    profile: ControlProfile,
) -> Option<usize> {
    let scale = layout.scale;
    let panel = layout.panel;
    let (px, py) = (panel.min.x as i32, panel.min.y as i32);
    let (pw, ph) = (panel.width() as i32, panel.height() as i32);
    fb.fill_rounded_rect(px, py, pw, ph, 12, PANEL_BG);
    fb.draw_rect(px, py, pw, ph, PANEL_EDGE);
    // Franja superior con el color de la jugada.
    let tint = kind_tint(view.kind);
    fb.fill_rect(px + 1, py + 1, pw - 2, 3, tint);

    // Título chico y rol.
    let title_y = layout.title.min.y as i32;
    text::draw_text(
        fb,
        layout.title.min.x as i32,
        title_y,
        view.title,
        Color::WHITE,
        1,
    );
    if view.role == SetPieceRoleView::Keeper {
        let role = "ARQUERO";
        let role_x = layout.title.min.x as i32 + text::text_width(view.title, 1) + 6;
        let role_w = text::text_width(role, 1);
        fb.fill_rounded_rect(role_x - 3, title_y - 1, role_w + 6, text::text_height(1) + 2, 3, KEEPER.shade(0.3));
        text::draw_text(fb, role_x, title_y, role, KEEPER, 1);
    }

    // El único temporizador: un número grande a la derecha. No hay barra que
    // repita el mismo valor.
    let timer = view.timer_label();
    let timer_scale = if scale >= 0.75 { 3 } else { 2 };
    let timer_x = layout.timer.max.x as i32 - text::text_width(&timer, timer_scale);
    text::draw_text(
        fb,
        timer_x.max(layout.timer.min.x as i32),
        layout.timer.min.y as i32,
        &timer,
        timer_color(view.timer_fraction()),
        timer_scale,
    );

    // Ejecutor: una línea chica (la lista larga de elegibles ya no se dibuja).
    let mut taker_line = if view.role == SetPieceRoleView::Keeper {
        format!("Remata {}", view.taker)
    } else {
        view.taker.clone()
    };
    if let Some((skill, rating)) = view.taker_skill {
        taker_line.push_str(&format!(" · {skill} {rating}"));
    }
    if view.role == SetPieceRoleView::Shooter {
        taker_line.push_str(&format!(" · {}", view.taker_detail));
        taker_line.push_str(&format!(" · a {:.0} m", view.distance_to_goal));
    }
    if let Some(keeper) = &view.rival_keeper {
        if view.role == SetPieceRoleView::Keeper {
            taker_line.push_str(&format!(" · tu arco: {keeper}"));
        } else {
            taker_line.push_str(&format!(" · arquero rival: {keeper}"));
        }
    }
    if view.role == SetPieceRoleView::Shooter && view.taker_can_change {
        taker_line.push_str(" · R/F cambia");
    }
    let taker_line = text::truncate(
        &taker_line,
        layout.taker.width() as i32,
        1,
    );
    text::draw_text(
        fb,
        layout.taker.min.x as i32,
        layout.taker.min.y as i32,
        &taker_line,
        MUTED,
        1,
    );

    draw_goal_strip(fb, view, layout);
    draw_power(fb, view, layout);
    draw_options(fb, view, layout, profile);
    view.nearest_target()
}

fn kind_tint(kind: RestartKind) -> Color {
    match kind {
        RestartKind::ThrowIn => Color::rgb(80, 170, 220),
        RestartKind::GoalKick => Color::rgb(110, 160, 240),
        RestartKind::Corner => Color::rgb(250, 200, 70),
        RestartKind::FreeKick => Color::rgb(225, 238, 232),
        RestartKind::Penalty => Color::rgb(250, 120, 60),
        RestartKind::Kickoff => Color::rgb(160, 220, 140),
    }
}

fn timer_color(fraction: f32) -> Color {
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.5 {
        Color::rgb(90, 220, 120)
    } else if fraction > 0.2 {
        Color::rgb(250, 210, 60)
    } else {
        Color::rgb(240, 80, 60)
    }
}

/// Tira compacta del arco: tres zonas, la activa iluminada y la mira marcada.
///
/// Reemplaza a la grilla grande con red: sigue sirviendo para clickear un palo
/// con el mouse, pero ocupa un renglón.
fn draw_goal_strip(fb: &mut Framebuffer, view: &SetPieceView, layout: &SetPieceLayout) {
    let aim = layout.aim;
    let (ax, ay) = (aim.min.x as i32, aim.min.y as i32);
    let (aw, ah) = (aim.width() as i32, aim.height() as i32);
    fb.fill_rounded_rect(ax, ay, aw, ah, 4, PANEL_INNER);
    for index in 0..3 {
        let zone = layout.zone(index);
        let active = view.zone == index;
        if active {
            let tint = if view.role == SetPieceRoleView::Keeper {
                Color::rgb(30, 72, 96)
            } else {
                Color::rgb(74, 84, 26)
            };
            fb.fill_rect(
                zone.min.x as i32,
                zone.min.y as i32,
                zone.width() as i32,
                zone.height() as i32,
                tint,
            );
        }
        if index > 0 {
            fb.draw_line(
                zone.min.x as i32,
                ay,
                zone.min.x as i32,
                ay + ah,
                Color::rgb(56, 80, 92),
            );
        }
        let label = ["IZQ", "CENTRO", "DER"][index];
        if zone.width() >= (text::text_width(label, 1) + 6) as f32 {
            text::draw_text_centered(
                fb,
                zone.center().x as i32,
                ay + ah - text::text_height(1) - 1,
                label,
                if active {
                    AIM
                } else {
                    Color::rgb(70, 96, 110)
                },
                1,
            );
        }
    }
    fb.draw_rect(ax, ay, aw, ah, PANEL_EDGE);
    // Marcador en la posición real de la mira dentro del arco.
    let cx = ax + (aw as f32 * view.aim_marker_fraction()) as i32;
    let cy = ay + ah / 2 - 2;
    if view.role == SetPieceRoleView::Keeper {
        fb.fill_circle(cx, cy, 3, KEEPER);
        fb.draw_line(cx, cy + 3, cx - 3, cy + 6, KEEPER);
        fb.draw_line(cx, cy + 3, cx + 3, cy + 6, KEEPER);
    } else {
        fb.draw_circle(cx, cy, 3, AIM);
        fb.draw_line(cx - 5, cy, cx + 5, cy, AIM);
        fb.draw_line(cx, cy - 5, cx, cy + 5, AIM);
    }
}

/// Barra de potencia grande (o el aviso de que en esta jugada manda la mira).
fn draw_power(fb: &mut Framebuffer, view: &SetPieceView, layout: &SetPieceLayout) {
    let label_y = layout.aim.min.y as i32 + layout.aim.height() as i32 + (6.0 * layout.scale) as i32;
    let left_x = layout.aim.min.x as i32;
    let right_x = layout.panel.max.x as i32 - (12.0 * layout.scale) as i32;
    // Lectura de la mira (distancia del envío y ángulo): vive en el panel, no
    // encima de la cancha, donde se pisaba con los nombres de los jugadores.
    let readout = if view.role == SetPieceRoleView::Shooter {
        format!(
            "{:.0} m · {:+.0}°",
            view.ball.distance(view.aim_target),
            view.aim_offset_degrees()
        )
    } else {
        String::new()
    };
    let readout_w = if readout.is_empty() {
        0
    } else {
        text::text_width(&readout, 1) + 10
    };
    let label_room = (right_x - left_x - readout_w).max(40);
    if layout.power.width() <= 0.0 {
        let note = if view.role == SetPieceRoleView::Keeper {
            format!("Palo: {} · estirá al rematar", view.zone_label)
        } else {
            "La mira define el centro: la potencia no cambia el envío".to_string()
        };
        text::draw_text(
            fb,
            left_x,
            label_y,
            &text::truncate(&note, label_room, 1),
            MUTED,
            1,
        );
    } else {
        let bar = layout.power;
        let (bx, by) = (bar.min.x as i32, bar.min.y as i32);
        let (bw, bh) = (bar.width() as i32, bar.height() as i32);
        let mut label = view.power_label().to_uppercase();
        if view.has_shot() {
            // Altura buscada del remate: se elige con los modificadores del
            // remate (o el stick derecho) y cambia dónde cruza el balón el arco.
            label.push_str(&format!(" · ALTURA {}", view.height_label()));
        }
        if view.charging {
            label.push_str(" · soltá");
        }
        text::draw_text(
            fb,
            left_x,
            label_y,
            &text::truncate(&label, label_room, 1),
            MUTED,
            1,
        );
        fb.fill_rounded_rect(bx, by, bw, bh, 4, Color::rgb(18, 26, 34));
        let fill = (bw as f32 * view.power.clamp(0.0, 1.0)) as i32;
        if fill > 0 {
            let tint = POWER_LOW.lerp(POWER_HIGH, view.power.clamp(0.0, 1.0));
            fb.fill_rect(bx + 2, by + 2, fill.max(0), bh - 4, tint);
        }
        // Marcas de 25%.
        for quarter in 1..4 {
            let x = bx + bw * quarter / 4;
            fb.draw_line(x, by, x, by + bh, Color::rgb(10, 16, 22));
        }
        fb.draw_rect(bx, by, bw, bh, Color::rgb(54, 74, 86));
    }
    if !readout.is_empty() {
        text::draw_text(
            fb,
            right_x - text::text_width(&readout, 1),
            label_y,
            &readout,
            AIM,
            1,
        );
    }
}

/// Fila de opciones del motor: tecla + nombre corto, la recomendada destacada.
fn draw_options(
    fb: &mut Framebuffer,
    view: &SetPieceView,
    layout: &SetPieceLayout,
    profile: ControlProfile,
) {
    for (option, (action, rect)) in view.options.iter().zip(layout.options.iter()) {
        if option.action != *action {
            continue;
        }
        let (x, y) = (rect.min.x as i32, rect.min.y as i32);
        let (w, h) = (rect.width() as i32, rect.height() as i32);
        let recommended = option.highlighted && option.available;
        let (bg, border, label_color) = if !option.available {
            (Color::rgb(18, 24, 30), Color::rgb(44, 56, 64), Color::rgb(110, 124, 132))
        } else if recommended {
            (AIM.shade(0.30), AIM, Color::WHITE)
        } else {
            (CARD, Color::rgb(54, 76, 90), SOFT)
        };
        fb.fill_rounded_rect(x, y, w, h, 5, bg);
        fb.draw_rect(x, y, w, h, border);
        // Chip de la tecla, del mismo tamaño para todas.
        let key = view.devices.option_key_label(profile, *action);
        let key_w = text::text_width(key, 1) + 8;
        let key_x = x + 5;
        let key_y = y + h / 2 - text::text_height(1) / 2;
        fb.fill_rounded_rect(
            key_x,
            key_y - 2,
            key_w,
            text::text_height(1) + 4,
            3,
            if recommended {
                AIM.shade(0.5)
            } else {
                Color::rgb(12, 20, 26)
            },
        );
        text::draw_text_centered(fb, key_x + key_w / 2, key_y, key, label_color, 1);
        let label = text::truncate(option.label, w - key_w - 14, 1);
        text::draw_text(
            fb,
            key_x + key_w + 4,
            key_y,
            &label,
            label_color,
            1,
        );
        // La recomendada del motor lleva un punto a la derecha.
        if recommended {
            fb.fill_circle(x + w - 5, y + h / 2, 2, AIM);
        }
    }
}

// ---------------------------------------------------------------------------
// Mira y destinos sobre la cancha
// ---------------------------------------------------------------------------

/// Dibuja la mira/flecha del apuntado (o el guante del arquero) y los destinos
/// proyectados sobre la cancha.
///
/// El orden importa: primero los destinos y al final la mira, que queda arriba
/// de todo para no perderse entre los marcadores.
pub fn draw_pitch_overlay(
    fb: &mut Framebuffer,
    camera: &Camera,
    viewport: (u32, u32),
    view: &SetPieceView,
) {
    let nearest = view.nearest_target();
    if view.role == SetPieceRoleView::Keeper {
        draw_keeper_marker(fb, camera, viewport, view);
    }
    draw_targets_on_pitch(fb, camera, viewport, view, nearest);
    if view.role != SetPieceRoleView::Keeper {
        draw_aim(fb, camera, viewport, view);
    }
}

/// Guante del arquero humano en el palo elegido.
fn draw_keeper_marker(
    fb: &mut Framebuffer,
    camera: &Camera,
    viewport: (u32, u32),
    view: &SetPieceView,
) {
    let lateral = view.keeper_dive.y;
    let pitch = view.pitch;
    let goal_x = attacking_goal_in(view.attacking_dir, pitch).x;
    let (min_y, max_y) = pitch.goal_mouth_y();
    let target = Vec2::new(
        goal_x,
        (pitch.width / 2.0 + lateral * goal_aim_span(pitch)).clamp(min_y, max_y),
    );
    if let Some(projected) = camera.project(target, viewport) {
        let (px, py) = (projected.x as i32, projected.y as i32);
        fb.fill_circle(px, py, 9, KEEPER);
        fb.draw_circle(px, py, 9, Color::rgb(10, 30, 45));
        fb.draw_line(px, py - 20, px, py - 9, KEEPER);
    }
}

/// Flecha del apuntado con retícula, distancia y recorte al borde de cámara.
fn draw_aim(fb: &mut Framebuffer, camera: &Camera, viewport: (u32, u32), view: &SetPieceView) {
    let from = view.ball;
    let to = view.aim_target;
    let (Some(origin), Some(target)) =
        (camera.project(from, viewport), camera.project(to, viewport))
    else {
        return;
    };
    let raw = (
        origin.x as i32,
        origin.y as i32,
        target.x as i32,
        target.y as i32,
    );
    // Si el objetivo queda fuera de cámara, la flecha se recorta al borde: la
    // dirección se sigue viendo.
    let Some(((x0, y0), (x1, y1))) = clip_segment(raw, viewport) else {
        return;
    };
    draw_dashed_line(fb, x0, y0, x1, y1, AIM);
    // Cabeza de flecha en el destino.
    let dir = Vec2::new((x1 - x0) as f32, (y1 - y0) as f32).normalized_or(Vec2::X);
    let left = dir.rotate(2.6) * 12.0;
    let right = dir.rotate(-2.6) * 12.0;
    fb.draw_line_thick(x1, y1, x1 + left.x as i32, y1 + left.y as i32, 2, AIM);
    fb.draw_line_thick(x1, y1, x1 + right.x as i32, y1 + right.y as i32, 2, AIM);
    // Retícula con sombra para que se lea sobre la cancha y el arco.
    fb.draw_circle(x1, y1, 11, Color::rgb(20, 22, 10));
    fb.draw_circle(x1, y1, 9, AIM);
    fb.fill_circle(x1, y1, 2, AIM);
    fb.draw_line_thick(x1 - 15, y1, x1 + 15, y1, 2, AIM);
    fb.draw_line_thick(x1, y1 - 15, x1, y1 + 15, 2, AIM);
}

/// Marcadores de los destinos sobre la cancha, con su nombre corto al lado; el
/// más cercano a la mira resalta.
fn draw_targets_on_pitch(
    fb: &mut Framebuffer,
    camera: &Camera,
    viewport: (u32, u32),
    view: &SetPieceView,
    nearest: Option<usize>,
) {
    for (index, target) in view.targets.iter().enumerate() {
        let Some(projected) = camera.project(target.world, viewport) else {
            continue;
        };
        let (px, py) = (projected.x as i32, projected.y as i32);
        if px < 0 || py < 0 || px >= viewport.0 as i32 || py >= viewport.1 as i32 {
            continue;
        }
        let active = nearest == Some(index);
        let color = if active { TARGET_ACTIVE } else { TARGET };
        let radius = if active { 9 } else { 7 };
        fb.fill_circle(px, py, radius, Color::rgb(8, 16, 20));
        fb.draw_circle(px, py, radius, color);
        if active {
            fb.draw_circle(px, py, radius + 3, color);
        }
        let number = format!("{}", index + 1);
        text::draw_text_centered(fb, px, py - text::text_height(1) / 2, &number, color, 1);
        // Nombre corto junto al jugador (no una lista aparte). Se escalona para
        // que dos destinos vecinos no se pisen.
        let label = text::truncate(&target.label, 18, 1);
        let label_w = text::text_width(&label, 1);
        let lx = px + radius + 4;
        let ly = py - text::text_height(1) / 2 + (index % 2) as i32 * 10 - 5;
        fb.blend_rect(
            lx - 2,
            ly - 2,
            label_w + 4,
            text::text_height(1) + 4,
            Color::rgb(8, 16, 20),
            0.72,
        );
        text::draw_text(fb, lx, ly, &label, color, 1);
        if active && !target.detail.is_empty() {
            let detail = text::truncate(&target.detail, 18, 1);
            text::draw_text(fb, lx, ly + text::text_height(1) + 2, &detail, MUTED, 1);
        }
    }
}

/// Recorta el segmento al área visible con Liang-Barsky.
///
/// Devuelve los extremos ya dentro de la pantalla o `None` si no se ve nada.
fn clip_segment(
    segment: (i32, i32, i32, i32),
    viewport: (u32, u32),
) -> Option<((i32, i32), (i32, i32))> {
    let (x0, y0, x1, y1) = segment;
    let margin = 6.0;
    let (min_x, min_y) = (margin, margin);
    let (max_x, max_y) = (viewport.0 as f32 - margin, viewport.1 as f32 - margin);
    let dx = (x1 - x0) as f32;
    let dy = (y1 - y0) as f32;
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    let edges = [
        (-dx, x0 as f32 - min_x),
        (dx, max_x - x0 as f32),
        (-dy, y0 as f32 - min_y),
        (dy, max_y - y0 as f32),
    ];
    for (p, q) in edges {
        if p.abs() < 1e-6 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    Some((
        ((x0 as f32 + dx * t0) as i32, (y0 as f32 + dy * t0) as i32),
        ((x0 as f32 + dx * t1) as i32, (y0 as f32 + dy * t1) as i32),
    ))
}

fn draw_dashed_line(fb: &mut Framebuffer, x0: i32, y0: i32, x1: i32, y1: i32, color: Color) {
    let delta = Vec2::new((x1 - x0) as f32, (y1 - y0) as f32);
    let length = delta.length();
    if length < 1.0 {
        return;
    }
    let dir = delta / length;
    let dash = 8.0;
    let mut travelled = 0.0;
    while travelled < length {
        let start = travelled;
        let end = (travelled + dash).min(length);
        let a = Vec2::new(x0 as f32, y0 as f32) + dir * start;
        let b = Vec2::new(x0 as f32, y0 as f32) + dir * end;
        fb.draw_line_thick(a.x as i32, a.y as i32, b.x as i32, b.y as i32, 2, color);
        travelled += dash * 2.0;
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{CompetitionRules, World};
    use rb_sim::geometry::{PITCH_LENGTH, PITCH_WIDTH};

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

    fn penalty_engine(human_team: usize) -> MatchEngine {
        let mut engine = engine_for_setpiece();
        engine.set_human_team(Some(human_team));
        engine.begin_penalty(0);
        for _ in 0..600 {
            engine.step(1.0 / 60.0);
            if engine.set_piece_kind() == Some(RestartKind::Penalty) {
                break;
            }
        }
        engine
    }

    /// Vista sintética para probar el dibujo sin motor.
    fn preview_view(kind: RestartKind, role: SetPieceRoleView) -> SetPieceView {
        let attacking_dir = 1.0;
        let ball = Vec2::new(80.0, 34.0);
        let aim = Vec2::new(1.0, 0.4).normalized_or(Vec2::X);
        let goal = attacking_goal(attacking_dir);
        let zone = rb_ui::zone_for_lateral(rb_ui::screen_lateral(aim.y, attacking_dir));
        let options = if role == SetPieceRoleView::Keeper {
            Vec::new()
        } else {
            rb_sim::options_for_restart(kind, ball.distance(goal), false)
        };
        let focus = focus_action(&options);
        let targets: Vec<SetPieceTargetHint> = (0..3)
            .map(|zone| SetPieceTargetHint {
                label: rb_ui::zone_label(zone).to_string(),
                detail: "a 12 m".to_string(),
                world: Vec2::new(goal.x, PITCH_WIDTH / 2.0 + zone as f32 - 1.0),
                lateral: Some(zone as f32 - 1.0),
            })
            .collect();
        SetPieceView {
            kind,
            role,
            title: rb_ui::kind_label(kind),
            taker: "#10 GÓMEZ".to_string(),
            taker_detail: "LOCAL · P1".to_string(),
            taker_skill: Some(("pase", 88)),
            rival_keeper: Some("#1 RIVAL".to_string()),
            remaining: 5.5,
            total: 8.0,
            aim,
            aim_target: aim_target(
                kind,
                focus,
                ball,
                aim,
                0.7,
                attacking_dir,
            ),
            power: 0.7,
            height: 0.0,
            charging: false,
            power_matters: power_matters(
                kind,
                &options,
                ball,
                aim,
                attacking_dir,
                PitchGeometry::STANDARD,
                role,
            ),
            zone,
            zone_label: rb_ui::zone_label(zone),
            keeper_dive: Vec2::ZERO,
            options,
            targets,
            taker_can_change: role == SetPieceRoleView::Shooter,
            devices: SetPieceDevices::ALL,
            distance_to_goal: ball.distance(goal),
            ball,
            attacking_dir,
            pitch: PitchGeometry::STANDARD,
        }
    }

    fn actions(view: &SetPieceView) -> Vec<SetPieceAction> {
        view.options.iter().map(|option| option.action).collect()
    }

    #[test]
    fn the_height_of_the_shot_is_shown_in_words() {
        let mut view = preview_view(RestartKind::FreeKick, SetPieceRoleView::Shooter);
        assert!(view.has_shot(), "un tiro libre ofrece remate");
        assert_eq!(view.height_label(), "MEDIA");
        view.height = -1.0;
        assert_eq!(view.height_label(), "RASA");
        view.height = -0.5;
        assert_eq!(view.height_label(), "RASA");
        view.height = 0.9;
        assert_eq!(view.height_label(), "ALTA");
        // Sin remate disponible (lateral) no se muestra altura.
        let throw_in = preview_view(RestartKind::ThrowIn, SetPieceRoleView::Shooter);
        assert!(!throw_in.has_shot());
    }

    fn layout_for(view: &SetPieceView) -> SetPieceLayout {
        layout(
            1280,
            720,
            view.role == SetPieceRoleView::Keeper,
            &actions(view),
            view.power_matters,
        )
    }

    // -- Opciones: el motor es la única fuente ---------------------------

    #[test]
    fn every_restart_offers_engine_options_with_short_texts() {
        for kind in [
            RestartKind::Kickoff,
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            assert!(!rb_ui::kind_label(kind).is_empty());
            let options = rb_sim::options_for_restart(kind, 30.0, false);
            assert!(!options.is_empty(), "{kind:?} sin opciones");
            // 2 a 4 opciones: la fila mínima del panel.
            assert!(options.len() <= 4, "{kind:?} ofrece demasiadas");
            for (index, option) in options.iter().enumerate() {
                assert!(!option.label.is_empty());
                assert!(!option.key_hint.is_empty());
                for other in &options[index + 1..] {
                    assert_ne!(option.action, other.action, "{kind:?} repite acción");
                }
            }
            assert!(options.iter().filter(|option| option.highlighted).count() <= 1);
        }
    }

    #[test]
    fn every_option_has_its_own_key_in_each_play() {
        let profiles = [ControlProfile::Classic, ControlProfile::Pes];
        for kind in [
            RestartKind::Kickoff,
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            let options = rb_sim::options_for_restart(kind, 30.0, false);
            for profile in profiles {
                let mut keys = Vec::new();
                let mut pads = Vec::new();
                for option in &options {
                    let key = profile.set_piece_key(option.action);
                    let pad = profile.set_piece_pad_button(option.action);
                    assert!(!keys.contains(&key), "{kind:?} {profile:?}: tecla repetida");
                    assert!(!pads.contains(&pad), "{kind:?} {profile:?}: botón repetido");
                    assert!(!profile.set_piece_key_label(option.action).is_empty());
                    assert!(!profile.set_piece_pad_label(option.action).is_empty());
                    keys.push(key);
                    pads.push(pad);
                }
            }
        }
    }

    #[test]
    fn view_takes_options_and_recommendation_from_the_engine() {
        let engine = penalty_engine(0);
        let view =
            SetPieceView::from_engine(&engine, Some(0), 0.6, SetPieceDevices::keyboard_and_mouse())
                .expect("penal en curso");
        assert_eq!(view.options, engine.set_piece_options());
        assert_eq!(
            focus_action(&view.options),
            Some(SetPieceAction::Penalty)
        );
        // El penal sólo ofrece rematar (la opción del motor que apunta al arco).
        assert_eq!(view.options.len(), 1);
        assert!(view.options[0].aims_at_goal);
        // La recomendación es la del motor: en un penal no marca ninguna
        // porque no hay nada que elegir; en un tiro libre cerca marca el remate.
        assert!(!view.options[0].highlighted);
        let free = rb_sim::options_for_restart(RestartKind::FreeKick, 20.0, false);
        assert_eq!(focus_action(&free), Some(SetPieceAction::Shot));
        assert!(free.iter().any(|option| option.highlighted));
        // La vista es la del penal en curso: título, ejecutor y rival.
        assert_eq!(view.kind, RestartKind::Penalty);
        assert!(view.title.contains("PENAL"));
        assert!(view.taker.starts_with('#'));
        assert!(view.rival_keeper.is_some());
        assert!(view.charging, "la potencia cargada manda sobre la confirmada");
        assert!(view.power > 0.5);
        assert_eq!(view.targets.len(), 3);
        assert!(view.nearest_target().is_some());
        assert!(view.timer_fraction() > 0.0 && view.timer_fraction() <= 1.0);
    }

    // -- Geometría de la mira: la misma que el motor ---------------------

    #[test]
    fn aim_target_matches_the_engine_geometry() {
        let pitch = PitchGeometry::STANDARD;
        let ball = Vec2::new(40.0, 20.0);
        // Dirección unitaria como la que manda el motor.
        let aim = Vec2::new(0.8, 0.6);
        let goal = attacking_goal(1.0);
        let span = goal_aim_span(pitch);
        assert!((span - 3.41).abs() < 1e-4, "goal_width/2 - 0.25: {span}");

        // Lateral: pos + aim * (12 + power * 18) · engine.rs (ThrowIn).
        let throw = aim_target(RestartKind::ThrowIn, Some(SetPieceAction::ThrowIn), ball, aim, 0.5, 1.0);
        assert!((throw - (ball + aim * 21.0)).length() < 1e-4, "{throw:?}");

        // Saque de arco: pos + aim * (35 + power * 35) · engine.rs (GoalKick).
        let goal_kick = aim_target(
            RestartKind::GoalKick,
            Some(SetPieceAction::LongKick),
            ball,
            aim,
            0.5,
            1.0,
        );
        assert!((goal_kick - (ball + aim * 52.5)).length() < 1e-4, "{goal_kick:?}");

        // Córner: (6 | largo - 6, centro + aim.y * 7) · engine.rs (Corner).
        let corner = aim_target(RestartKind::Corner, Some(SetPieceAction::Cross), ball, aim, 0.7, 1.0);
        assert!((corner.x - (pitch.length - 6.0)).abs() < 1e-4);
        assert!((corner.y - (pitch.width / 2.0 + aim.y * 7.0)).abs() < 1e-4);

        // Tiro libre al arco: boca del arco · shoot_aimed_kind.
        let shot = aim_target(RestartKind::FreeKick, Some(SetPieceAction::Shot), ball, aim, 0.7, 1.0);
        assert!((shot.x - goal.x).abs() < 1e-4);
        assert!((shot.y - (goal.y + aim.y * span)).abs() < 1e-4, "{shot:?}");

        // Tiro libre al área: (12 | largo - 12, centro + aim.y * 8).
        let cross = aim_target(RestartKind::FreeKick, Some(SetPieceAction::Cross), ball, aim, 0.7, 1.0);
        assert!((cross.x - (pitch.length - 12.0)).abs() < 1e-4);
        assert!((cross.y - (pitch.width / 2.0 + aim.y * 8.0)).abs() < 1e-4);

        // Penal: misma boca que el remate.
        let penalty = aim_target(RestartKind::Penalty, Some(SetPieceAction::Penalty), ball, aim, 0.7, 1.0);
        assert!((penalty.x - goal.x).abs() < 1e-4);
        assert!((penalty.y - (goal.y + aim.y * span)).abs() < 1e-4);

        // Atacando al otro lado, todo se refleja.
        let mirrored = aim_target(RestartKind::Corner, Some(SetPieceAction::Cross), Vec2::new(20.0, 20.0), Vec2::new(-0.8, 0.6), 0.7, -1.0);
        assert!(mirrored.x < 10.0);
    }

    #[test]
    fn shot_and_penalty_targets_stay_inside_the_goal_mouth() {
        let pitch = PitchGeometry::STANDARD;
        let (min_y, max_y) = pitch.goal_mouth_y();
        let ball = Vec2::new(90.0, 34.0);
        for lateral in [-1.0f32, -0.6, 0.0, 0.6, 1.0] {
            let aim = Vec2::new(1.0, lateral).normalized_or(Vec2::X);
            for (kind, action) in [
                (RestartKind::FreeKick, SetPieceAction::Shot),
                (RestartKind::Penalty, SetPieceAction::Penalty),
            ] {
                let target = aim_target(kind, Some(action), ball, aim, 0.7, 1.0);
                assert!(
                    target.y >= min_y - 1e-3 && target.y <= max_y + 1e-3,
                    "{kind:?} lateral {lateral}: {target:?} fuera de {min_y}..{max_y}"
                );
            }
        }
    }

    #[test]
    fn aim_target_never_leaves_the_pitch() {
        let ball = Vec2::new(80.0, 34.0);
        for kind in [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::FreeKick,
            RestartKind::Corner,
            RestartKind::Penalty,
            RestartKind::Kickoff,
        ] {
            for aim in [
                Vec2::new(-1.0, -1.0),
                Vec2::new(1.0, 1.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(1.0, 0.0),
            ] {
                let target = aim_target(kind, None, ball, aim, 1.0, 1.0);
                assert!(
                    (0.0..=PITCH_LENGTH).contains(&target.x),
                    "{kind:?} {target:?}"
                );
                assert!(
                    (0.0..=PITCH_WIDTH).contains(&target.y),
                    "{kind:?} {target:?}"
                );
            }
        }
    }

    #[test]
    fn power_matters_only_where_the_engine_uses_it() {
        let ball = Vec2::new(80.0, 34.0);
        let aim = Vec2::new(1.0, 0.2).normalized_or(Vec2::X);
        let pitch = PitchGeometry::STANDARD;
        let role = SetPieceRoleView::Shooter;
        let matters = |kind: RestartKind| {
            let options = rb_sim::options_for_restart(kind, ball.distance(attacking_goal(1.0)), false);
            power_matters(kind, &options, ball, aim, 1.0, pitch, role)
        };
        // Lateral y saque de arco: la potencia estira el envío.
        assert!(matters(RestartKind::ThrowIn));
        assert!(matters(RestartKind::GoalKick));
        // Remate de tiro libre y penal: la opción del motor la declara cobrable.
        assert!(matters(RestartKind::FreeKick));
        assert!(matters(RestartKind::Penalty));
        // Córner: la zona la define la mira.
        assert!(!matters(RestartKind::Corner));
        // Arquero: nunca hay potencia.
        assert!(!power_matters(
            RestartKind::Penalty,
            &[],
            ball,
            aim,
            1.0,
            pitch,
            SetPieceRoleView::Keeper
        ));
    }

    // -- Layout y hit-test ----------------------------------------------

    #[test]
    fn layout_keeps_every_control_inside_the_panel_without_overlap() {
        for (width, height) in [(640, 360), (1280, 720), (1920, 1080)] {
            for keeper in [false, true] {
                for options in [
                    &[SetPieceAction::Shot][..],
                    &[SetPieceAction::Shot, SetPieceAction::Cross, SetPieceAction::Pass][..],
                ] {
                    let layout = layout(width, height, keeper, options, !keeper);
                    assert!(layout.panel.width() > 0.0);
                    assert!(layout.panel.max.x <= width as f32);
                    assert!(layout.panel.max.y <= height as f32);
                    assert!(layout.panel.min.y >= 0.0);
                    let controls = layout.controls();
                    for control in &controls {
                        assert!(
                            layout.panel.contains(control.center()),
                            "{width}x{height} keeper={keeper}: {control:?} fuera del panel"
                        );
                    }
                    // Sin solapes entre controles.
                    for (index, first) in controls.iter().enumerate() {
                        for second in &controls[index + 1..] {
                            assert!(
                                !first.contains(second.center()) && !second.contains(first.center()),
                                "{width}x{height}: {first:?} pisa a {second:?}"
                            );
                        }
                    }
                    // Las tres zonas cubren la tira del arco.
                    let covered: f32 = (0..3).map(|zone| layout.zone(zone).width()).sum();
                    assert!((covered - layout.aim.width()).abs() < 2.0);
                }
            }
        }
    }

    #[test]
    fn layout_hit_tests_options_power_and_zones() {
        let layout = layout(
            1280,
            720,
            false,
            &[SetPieceAction::Shot, SetPieceAction::Cross, SetPieceAction::Pass],
            true,
        );
        for (action, rect) in &layout.options {
            assert_eq!(
                layout.hit(rect.center().x as i32, rect.center().y as i32),
                Some(SetPieceHit::Action(*action))
            );
        }
        match layout.hit(
            layout.power.center().x as i32,
            layout.power.center().y as i32,
        ) {
            Some(SetPieceHit::Power(fraction)) => assert!((fraction - 0.5).abs() < 0.06),
            other => panic!("se esperaba potencia: {other:?}"),
        }
        match layout.hit(
            layout.power.min.x as i32 + 1,
            layout.power.center().y as i32,
        ) {
            Some(SetPieceHit::Power(fraction)) => assert!(fraction < 0.05),
            other => panic!("se esperaba potencia mínima: {other:?}"),
        }
        for zone in 0..3 {
            let rect = layout.zone(zone);
            assert_eq!(
                layout.hit(rect.center().x as i32, rect.center().y as i32),
                Some(SetPieceHit::Zone(zone))
            );
        }
        assert_eq!(layout.hit(2, 2), None);
    }

    #[test]
    fn each_option_is_reachable_by_click_and_by_its_key() {
        for kind in [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            let view = preview_view(kind, SetPieceRoleView::Shooter);
            let layout = layout_for(&view);
            assert_eq!(layout.options.len(), view.options.len(), "{kind:?}");
            for (option, (action, rect)) in view.options.iter().zip(layout.options.iter()) {
                assert_eq!(option.action, *action);
                // Click.
                assert_eq!(
                    layout.hit(rect.center().x as i32, rect.center().y as i32),
                    Some(SetPieceHit::Action(*action)),
                    "{kind:?} {:?} no se clickea",
                    option.action
                );
                // Tecla (perfil clásico y PES, cada una mapea a esta acción).
                for profile in [ControlProfile::Classic, ControlProfile::Pes] {
                    assert_eq!(
                        profile.set_piece_key(*action),
                        profile.set_piece_key(option.action)
                    );
                    assert!(!profile.set_piece_key_label(*action).is_empty());
                }
            }
        }
    }

    #[test]
    fn there_is_a_single_timer_and_it_is_the_big_readout() {
        for kind in [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            let view = preview_view(kind, SetPieceRoleView::Shooter);
            let layout = layout_for(&view);
            // Un solo rectángulo de temporizador en el encabezado, sin barra
            // paralela que repita el mismo valor.
            assert!(layout.timer.width() > 0.0);
            assert!(layout.timer.min.y < layout.aim.min.y);
            let label = view.timer_label();
            assert_eq!(label.matches('s').count(), 1, "{label}");
            assert!(label.chars().any(|c| c.is_ascii_digit()));
        }
    }

    #[test]
    fn power_bar_is_absent_when_the_play_does_not_use_power() {
        let corner = preview_view(RestartKind::Corner, SetPieceRoleView::Shooter);
        assert!(!corner.power_matters);
        assert_eq!(layout_for(&corner).power.width(), 0.0);
        let throw_in = preview_view(RestartKind::ThrowIn, SetPieceRoleView::Shooter);
        assert!(throw_in.power_matters);
        assert!(layout_for(&throw_in).power.width() > 0.0);
        // El arquero de un penal no carga potencia: elige palo.
        let keeper = preview_view(RestartKind::Penalty, SetPieceRoleView::Keeper);
        assert!(keeper.options.is_empty());
        assert_eq!(layout_for(&keeper).power.width(), 0.0);
    }

    // -- Dibujo ---------------------------------------------------------

    #[test]
    fn panel_draws_for_every_kind_and_role() {
        let kinds = [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ];
        let mut frames = Vec::new();
        for kind in kinds {
            for role in [SetPieceRoleView::Shooter, SetPieceRoleView::Keeper] {
                let view = preview_view(kind, role);
                let layout = layout_for(&view);
                let mut fb = Framebuffer::new(1280, 720);
                fb.clear(Color::BLACK);
                let nearest = draw(&mut fb, &view, &layout, ControlProfile::Classic);
                assert!(
                    fb.pixels().iter().any(|pixel| *pixel != 0),
                    "{kind:?} {role:?} no dibuja"
                );
                assert!(nearest.is_some(), "{kind:?} {role:?} sin destino cercano");
                frames.push(fb.pixels().to_vec());
            }
        }
        // Cada jugada se ve distinta de la anterior.
        for pair in frames.windows(2) {
            assert_ne!(pair[0], pair[1]);
        }
    }

    #[test]
    fn panel_draw_is_deterministic() {
        let view = preview_view(RestartKind::Corner, SetPieceRoleView::Shooter);
        let layout = layout_for(&view);
        let mut first = Framebuffer::new(1280, 720);
        let mut second = Framebuffer::new(1280, 720);
        draw(&mut first, &view, &layout, ControlProfile::Classic);
        draw(&mut second, &view, &layout, ControlProfile::Classic);
        assert_eq!(first.pixels(), second.pixels());
    }

    #[test]
    fn pitch_overlay_draws_aim_and_targets_without_window() {
        // Cámara picada de QA: todo el frente del área entra en el encuadre.
        let camera = Camera::new(
            rb_render::Vec3::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5, 110.0),
            rb_render::Vec3::new(PITCH_LENGTH * 0.5 + 2.5, PITCH_WIDTH * 0.5, 0.0),
            70f32.to_radians(),
        );
        let mut view = preview_view(RestartKind::Corner, SetPieceRoleView::Shooter);
        view.ball = Vec2::new(PITCH_LENGTH - 0.5, 1.0);
        view.aim_target = Vec2::new(PITCH_LENGTH - 6.0, 40.0);
        view.targets = vec![
            SetPieceTargetHint {
                label: "#9 ROMERO".to_string(),
                detail: "Primer palo".to_string(),
                world: Vec2::new(PITCH_LENGTH - 5.0, 30.0),
                lateral: None,
            },
            SetPieceTargetHint {
                label: "#4 PÉREZ".to_string(),
                detail: "Segundo palo".to_string(),
                world: Vec2::new(PITCH_LENGTH - 8.0, 38.0),
                lateral: None,
            },
        ];
        let mut fb = Framebuffer::new(1280, 720);
        fb.clear(Color::BLACK);
        draw_pitch_overlay(&mut fb, &camera, (1280, 720), &view);
        assert!(fb.pixels().iter().any(|pixel| *pixel != 0));
        // Determinista.
        let first = fb.pixels().to_vec();
        let mut again = Framebuffer::new(1280, 720);
        again.clear(Color::BLACK);
        draw_pitch_overlay(&mut again, &camera, (1280, 720), &view);
        assert_eq!(first, again.pixels());
    }

    #[test]
    fn clip_segment_keeps_only_the_visible_part() {
        let viewport = (1280, 720);
        // Entero adentro: no cambia.
        assert_eq!(
            clip_segment((100, 100, 300, 200), viewport),
            Some(((100, 100), (300, 200)))
        );
        // Sale por la derecha: se corta en el borde.
        let crossing = clip_segment((600, 300, 2000, 300), viewport).unwrap();
        assert_eq!(crossing.0, (600, 300));
        assert!(crossing.1 .0 < 1280 && crossing.1 .0 > 1200);
        // Cruza toda la pantalla: se conserva el tramo visible.
        let through = clip_segment((-500, 360, 2000, 360), viewport).unwrap();
        assert!(through.0 .0 > 0);
        assert!(through.1 .0 < 1280);
        // Completamente afuera: no hay nada que dibujar.
        assert_eq!(clip_segment((-100, -100, -50, -50), viewport), None);
        assert_eq!(clip_segment((2000, 100, 2500, 200), viewport), None);
    }

    #[test]
    fn view_marks_the_human_keeper_and_his_dive() {
        let mut engine = penalty_engine(1);
        for _ in 0..30 {
            engine.apply_input(rb_sim::PlayerInput::move_towards(Vec2::new(0.0, 1.0)));
            engine.step(1.0 / 60.0);
        }
        let view =
            SetPieceView::from_engine(&engine, Some(1), 0.0, SetPieceDevices::keyboard_and_mouse())
                .expect("penal en curso");
        assert_eq!(view.role, SetPieceRoleView::Keeper);
        assert!(view.options.is_empty());
        assert!(view.targets.len() >= 3);
        assert!(view.zone_label == "Izquierda" || view.zone_label == "Derecha");
    }

    #[test]
    fn devices_from_the_multiplayer_setup() {
        let setup = rb_ui::MultiplayerSetup::default();
        let devices = SetPieceDevices::from_setup(&setup);
        assert!(devices.keyboard);
        assert!(devices.mouse);
        assert!(!devices.gamepad);
        let mut with_pad = rb_ui::MultiplayerSetup::new(rb_ui::MatchMode::TwoPlayers);
        with_pad.set_device(0, rb_ui::SlotDevice::Keyboard(rb_ui::KeyboardBlock::Main));
        with_pad.set_device(1, rb_ui::SlotDevice::Gamepad(0));
        let devices = SetPieceDevices::from_setup(&with_pad);
        assert!(devices.keyboard && devices.gamepad && devices.mouse);
    }

}
