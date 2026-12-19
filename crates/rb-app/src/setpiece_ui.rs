//! HUD de pelota parada pensado para jugarse cómodo y entenderse de un vistazo.
//!
//! El motor (`rb-sim`) resuelve la jugada: ventana de decisión en segundos
//! reales, apuntado, potencia y palo del arquero. Acá se arma la *vista* de esa
//! jugada (qué es, quién la ejecuta, qué puede hacer cada uno, cuánto queda) y
//! se dibuja el panel + la mira sobre la cancha. Todo lo que decide qué mostrar
//! es una función pura sobre datos del motor: se puede testear sin abrir
//! ventana y las capturas de QA usan el mismo camino que el partido.

use rb_core::math::{Rect, Vec2};
use rb_render::{text, Camera, Color, Framebuffer};
use rb_sim::geometry::PitchGeometry;
use rb_sim::{MatchEngine, RestartKind};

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
const PASS: Color = Color::rgb(40, 92, 148);
const SHOOT: Color = Color::rgb(138, 42, 42);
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

/// Acciones que entiende el motor durante una pelota parada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetPieceAction {
    /// Botón de remate: remate, centro, despeje o lateral según la jugada.
    Shoot,
    /// Botón de pase: pase corto al compañero.
    Pass,
}

/// Opción visible del panel (botón).
#[derive(Debug, Clone, PartialEq)]
pub struct SetPieceOption {
    pub action: SetPieceAction,
    pub label: &'static str,
    pub detail: &'static str,
    /// Se puede ejecutar en esta jugada.
    pub enabled: bool,
    /// Por qué no se puede (vacío cuando está habilitada).
    pub reason: &'static str,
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

/// Ejecutor elegible de la pelota parada, tal como se muestra en el panel:
/// quién es, qué habilidad se le mide y cuánto saca en ella.
#[derive(Debug, Clone, PartialEq)]
pub struct SetPieceTakerHint {
    /// Índice en la plantilla del equipo (lo que espera el motor).
    pub index: usize,
    /// Rótulo corto ("#10 GÓMEZ").
    pub label: String,
    /// Habilidad relevante del tipo de jugada ("pase", "remate"...).
    pub skill: &'static str,
    /// Puntaje 1..99 en esa habilidad.
    pub rating: u8,
    /// Es el ejecutor actual.
    pub is_current: bool,
    /// Es el arquero (sólo aparece en saques de arco).
    pub is_goalkeeper: bool,
}

impl SetPieceTakerHint {
    /// Texto compacto del chip: `"#10 GÓMEZ 88"`.
    pub fn chip_label(&self) -> String {
        format!("{} {}", self.label, self.rating)
    }

    /// Texto completo con la habilidad: `"#10 GÓMEZ · pase 88"` (lo usa el
    /// detalle de la tira y las pruebas).
    #[cfg(test)]
    pub fn full_label(&self) -> String {
        format!("{} · {} {}", self.label, self.skill, self.rating)
    }
}

/// Acción que expone el motor para la jugada en curso, con su tecla.
///
/// Es el repertorio real (no la lista fija de dos botones del panel): remate,
/// centro, pase corto, despeje... según el tipo de reinicio. Se muestra entero,
/// con las no disponibles marcadas.
#[derive(Debug, Clone, PartialEq)]
pub struct SetPieceEngineAction {
    pub label: &'static str,
    pub key: &'static str,
    pub available: bool,
    pub highlighted: bool,
    /// En un indirecto, el remate no vale gol sin un toque previo.
    pub requires_touch: bool,
}

/// Traduce las opciones del motor a la lista que dibuja el panel.
pub fn engine_actions(options: &[rb_sim::SetPieceOption]) -> Vec<SetPieceEngineAction> {
    options
        .iter()
        .map(|option| SetPieceEngineAction {
            label: option.label,
            key: option.key_hint,
            available: option.available,
            highlighted: option.highlighted,
            requires_touch: option.requires_touch,
        })
        .collect()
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

    /// Dos líneas como máximo con las teclas de cada dispositivo.
    pub fn lines(self, profile: ControlProfile, role: SetPieceRoleView) -> Vec<String> {
        if role == SetPieceRoleView::Keeper {
            let mut keeper = String::new();
            if self.keyboard {
                keeper.push_str(&format!(
                    "TECLADO {} o A/D elegir palo",
                    profile.move_label()
                ));
            }
            if self.mouse {
                if !keeper.is_empty() {
                    keeper.push_str(" · ");
                }
                keeper.push_str("MOUSE click en el arco");
            }
            let mut lines = Vec::new();
            if !keeper.is_empty() {
                lines.push(keeper);
            }
            if self.gamepad {
                lines.push("GAMEPAD stick o D-pad elegir palo · estirá al rematar".to_string());
            }
            if lines.is_empty() {
                lines.push("Conectá un teclado, mouse o gamepad para atajar".to_string());
            }
            return lines;
        }
        let mut keyboard = String::new();
        if self.keyboard {
            keyboard.push_str(&format!(
                "TECLADO {} apuntar · {} remate (mantener) · {} pase · Q/E destino · R/F ejecutor",
                profile.move_label(),
                profile.key_shoot_label(),
                profile.key_pass_label()
            ));
        }
        if self.mouse {
            if !keyboard.is_empty() {
                keyboard.push_str(" · ");
            }
            keyboard.push_str("MOUSE click en arco, potencia, botón o destino");
        }
        let mut lines = Vec::new();
        if !keyboard.is_empty() {
            lines.push(keyboard);
        }
        if self.gamepad {
            lines.push(format!(
                "GAMEPAD stick apuntar · D-pad destino · {} · LB/RB ejecutor",
                profile.pad_pass_shoot_label(),
            ));
        }
        if lines.is_empty() {
            lines.push("Conectá un teclado, mouse o gamepad para ejecutar la jugada".to_string());
        }
        lines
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
    /// Explicación de una línea de la jugada.
    pub subtitle: &'static str,
    /// Quién ejecuta ("#10 GÓMEZ").
    pub taker: String,
    /// Equipo y ranura humana que ejecuta ("LOCAL · P1").
    pub taker_detail: String,
    /// Arquero rival en un penal.
    pub rival_keeper: Option<String>,
    pub remaining: f32,
    pub total: f32,
    /// Dirección de apuntado actual (-1..1 en cada eje).
    pub aim: Vec2,
    /// Punto del mundo al que apunta la mira.
    pub aim_target: Vec2,
    /// Potencia efectiva que se muestra (cargada o confirmada).
    pub power: f32,
    /// Se está cargando el botón de remate en este instante.
    pub charging: bool,
    /// La potencia cambia algo en esta jugada.
    pub power_matters: bool,
    /// Zona del arco resaltada (0 izquierda, 1 centro, 2 derecha).
    pub zone: usize,
    pub zone_label: &'static str,
    /// Palo elegido por el arquero humano (-1..1), si corresponde.
    pub keeper_dive: Vec2,
    pub options: Vec<SetPieceOption>,
    /// Todas las acciones que expone el motor para esta jugada, con su tecla.
    pub engine_actions: Vec<SetPieceEngineAction>,
    pub targets: Vec<SetPieceTargetHint>,
    /// Ejecutores elegibles, mejor primero; el actual marcado.
    pub takers: Vec<SetPieceTakerHint>,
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
        let taker = engine.teams[team].players.get(owner.player)?;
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
        let aim = hud.aim.normalized_or(Vec2::new(attacking_dir, 0.0));
        let aim_target = aim_target_in(hud.kind, ball, aim, power, attacking_dir, engine.pitch);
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
        // Ejecutores elegibles del reinicio: el motor los ordena por la
        // habilidad que importa y marca al actual.
        // El arquero que ataja un penal no elige ejecutores: la tira es del
        // que saca.
        let takers: Vec<SetPieceTakerHint> = if role == SetPieceRoleView::Keeper {
            Vec::new()
        } else {
            engine
                .set_piece_takers()
                .into_iter()
                .map(|taker| {
                    let player = &engine.teams[team].players[taker.index];
                    SetPieceTakerHint {
                        index: taker.index,
                        label: format!("#{} {}", player.number, player.short_name),
                        skill: taker.skill.label(),
                        rating: taker.rating,
                        is_current: taker.is_current,
                        is_goalkeeper: taker.is_goalkeeper,
                    }
                })
                .collect()
        };
        let taker_can_change =
            role == SetPieceRoleView::Shooter && engine.set_piece_taker_slot().is_some();
        Some(SetPieceView {
            pitch: engine.pitch,
            kind: hud.kind,
            role,
            title: rb_ui::kind_label(hud.kind),
            subtitle: play_hint(hud.kind, role),
            taker: format!("#{} {}", taker.number, taker.short_name),
            taker_detail,
            rival_keeper,
            remaining: hud.remaining,
            total: hud.total,
            aim,
            aim_target,
            power,
            charging: charge > 0.0,
            power_matters: power_matters(hud.kind, role),
            zone: hud.zone(),
            zone_label: rb_ui::zone_label(hud.zone()),
            keeper_dive: hud.keeper_dive,
            options: options_for(hud.kind, role, distance_to_goal),
            engine_actions: if role == SetPieceRoleView::Keeper {
                Vec::new()
            } else {
                engine_actions(&engine.set_piece_options())
            },
            targets: targets_for(engine, team, owner.player, &hud, goal),
            takers,
            taker_can_change,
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

    /// Texto del temporizador con décimas ("6.4 s").
    pub fn timer_label(&self) -> String {
        rb_ui::timer_label(self.remaining)
    }

    /// Opción del panel para una acción (habilitada o no).
    pub fn option(&self, action: SetPieceAction) -> Option<&SetPieceOption> {
        self.options.iter().find(|option| option.action == action)
    }

    /// Si la acción se puede ejecutar en esta jugada.
    pub fn action_enabled(&self, action: SetPieceAction) -> bool {
        self.option(action).map(|option| option.enabled).unwrap_or(false)
    }

    /// Potencia en porcentaje ("Potencia 62%").
    pub fn power_label(&self) -> String {
        rb_ui::power_label(self.power)
    }

    /// Explicación de qué hace la potencia en esta jugada (una línea).
    pub fn power_explanation(&self) -> String {
        if !self.power_matters {
            "Sin potencia: manda la mira".to_string()
        } else {
            format!("{} · {}", self.power_label(), power_effect(self.kind))
        }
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

/// Explicación corta de la jugada (qué se puede hacer).
pub fn play_hint(kind: RestartKind, role: SetPieceRoleView) -> &'static str {
    if role == SetPieceRoleView::Keeper {
        return "Penal: elegí tu palo y estirá cuando el rival remate.";
    }
    match kind {
        RestartKind::ThrowIn => "Lateral: apuntá al compañero y cargá la fuerza del saque.",
        RestartKind::GoalKick => "Saque de arco: pase corto al pie o despeje largo al espacio.",
        RestartKind::FreeKick => {
            "Tiro libre: rematá si estás cerca del arco; si no, centro al área."
        }
        RestartKind::Corner => "Córner: la mira elige la zona; el centro busca al cabeceador.",
        RestartKind::Penalty => "Penal: elegí palo y potencia; el arquero elige su estirada.",
        RestartKind::Kickoff => "Saque inicial: elegí dirección y potencia del pase.",
    }
}

/// Si la potencia cambia el resultado de la jugada.
pub fn power_matters(kind: RestartKind, role: SetPieceRoleView) -> bool {
    if role == SetPieceRoleView::Keeper {
        return false;
    }
    !matches!(kind, RestartKind::Corner)
}

/// Opciones (botones) que se ofrecen según la jugada y el rol.
///
/// La lista es completa: muestra los dos botones que entiende el panel aunque
/// uno no aplique en esa jugada, marcado como deshabilitado con el motivo. Así
/// el jugador ve el repertorio entero y entiende por qué un botón no responde
/// en vez de suponer que la jugada está limitada a una opción fija.
pub fn options_for(
    kind: RestartKind,
    role: SetPieceRoleView,
    distance_to_goal: f32,
) -> Vec<SetPieceOption> {
    if role == SetPieceRoleView::Keeper {
        return Vec::new();
    }
    let option = |action, label, detail| SetPieceOption {
        action,
        label,
        detail,
        enabled: true,
        reason: "",
    };
    let disabled = |action, label, reason| SetPieceOption {
        action,
        label,
        detail: "no disponible",
        enabled: false,
        reason,
    };
    match kind {
        RestartKind::ThrowIn => vec![
            option(SetPieceAction::Shoot, "Lateral", "apuntá y cargá"),
            disabled(
                SetPieceAction::Pass,
                "Pase",
                "igual que remate",
            ),
        ],
        RestartKind::GoalKick => vec![
            option(SetPieceAction::Shoot, "Despeje largo", "mantener: potencia"),
            option(SetPieceAction::Pass, "Pase al pie", "compañero corto"),
        ],
        RestartKind::FreeKick => {
            let shoot = if distance_to_goal < 32.0 {
                "Remate al arco"
            } else {
                "Centro al área"
            };
            vec![
                option(SetPieceAction::Shoot, shoot, "mantener: potencia"),
                option(SetPieceAction::Pass, "Pase corto", "al más cercano"),
            ]
        }
        RestartKind::Corner => vec![
            option(SetPieceAction::Shoot, "Centro al área", "la mira elige la zona"),
            disabled(
                SetPieceAction::Pass,
                "Pase",
                "igual que remate",
            ),
        ],
        RestartKind::Penalty => vec![
            option(SetPieceAction::Shoot, "Rematar", "mantener: potencia"),
            disabled(
                SetPieceAction::Pass,
                "Pase",
                "sólo se remata",
            ),
        ],
        RestartKind::Kickoff => vec![option(SetPieceAction::Pass, "Pase", "iniciar jugada")],
    }
}

/// Qué cambia la potencia en cada jugada, en una frase corta.
///
/// En el córner la potencia no interviene: la zona la define la mira. En el
/// resto escala el alcance del envío o la fuerza del remate.
pub fn power_effect(kind: RestartKind) -> &'static str {
    match kind {
        RestartKind::ThrowIn => "alcance",
        RestartKind::GoalKick => "alcance",
        RestartKind::FreeKick => "fuerza",
        RestartKind::Penalty => "fuerza",
        RestartKind::Corner => "no cambia el centro",
        RestartKind::Kickoff => "alcance",
    }
}

/// Punto al que apunta la mira, según la geometría que usa el motor.
#[cfg_attr(not(test), allow(dead_code))] // atajo de tests y capturas
pub fn aim_target(
    kind: RestartKind,
    ball: Vec2,
    aim: Vec2,
    power: f32,
    attacking_dir: f32,
) -> Vec2 {
    aim_target_in(
        kind,
        ball,
        aim,
        power,
        attacking_dir,
        PitchGeometry::STANDARD,
    )
}

/// Igual que [`aim_target`] sobre la cancha efectiva `pitch`.
pub fn aim_target_in(
    kind: RestartKind,
    ball: Vec2,
    aim: Vec2,
    power: f32,
    attacking_dir: f32,
    pitch: PitchGeometry,
) -> Vec2 {
    let goal = attacking_goal_in(attacking_dir, pitch);
    let aim = aim.normalized_or(Vec2::new(attacking_dir, 0.0));
    let power = power.clamp(0.0, 1.0);
    let width = pitch.width;
    match kind {
        RestartKind::ThrowIn => clamp_to_pitch_in(ball + aim * (12.0 + power * 18.0), pitch),
        RestartKind::GoalKick => clamp_to_pitch_in(ball + aim * (35.0 + power * 35.0), pitch),
        RestartKind::FreeKick => {
            if ball.distance(goal) < 32.0 {
                Vec2::new(
                    goal.x,
                    (width / 2.0 + aim.y.clamp(-1.0, 1.0) * 3.2)
                        .clamp(6.0, (width - 6.0).max(6.0)),
                )
            } else {
                Vec2::new(
                    if attacking_dir >= 0.0 {
                        pitch.length - 12.0
                    } else {
                        12.0
                    },
                    (width / 2.0 + aim.y.clamp(-1.0, 1.0) * 8.0)
                        .clamp(8.0, (width - 8.0).max(8.0)),
                )
            }
        }
        RestartKind::Corner => Vec2::new(
            if attacking_dir >= 0.0 {
                pitch.length - 6.0
            } else {
                6.0
            },
            (width / 2.0 + aim.y.clamp(-1.0, 1.0) * 7.0)
                .clamp(8.0, (width - 8.0).max(8.0)),
        ),
        RestartKind::Penalty => Vec2::new(
            goal.x,
            (width / 2.0 + aim.y.clamp(-1.0, 1.0) * 3.2)
                .clamp(width / 2.0 - 3.4, width / 2.0 + 3.4),
        ),
        RestartKind::Kickoff => clamp_to_pitch_in(ball + aim * 20.0, pitch),
    }
}

fn clamp_to_pitch_in(point: Vec2, pitch: PitchGeometry) -> Vec2 {
    Vec2::new(
        point.x.clamp(0.0, pitch.length),
        point.y.clamp(0.0, pitch.width),
    )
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
        let zone_hint = |zone: usize| {
            let screen = rb_ui::setpiece::lateral_for_zone(zone);
            let lateral = rb_ui::world_lateral(screen, attacking_dir);
            SetPieceTargetHint {
                label: rb_ui::zone_label(zone).to_string(),
                detail: if hud.human_is_keeper {
                    "estirada".to_string()
                } else {
                    "palo".to_string()
                },
                world: Vec2::new(goal.x, pitch.width / 2.0 + lateral * 3.2),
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
                label: assignment.role.label().to_string(),
                detail: format!("#{} {}", player.number, player.short_name),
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
    /// Zona del arco: apuntado del pateador o palo del arquero.
    Zone(usize),
    /// Barra de potencia: fracción clickeada, 0..1.
    Power(f32),
    /// Botón de acción.
    Action(SetPieceAction),
    /// Destino de la lista (compañero, zona o palo).
    Target(usize),
    /// Ejecutor de la lista de elegibles.
    Taker(usize),
}

/// Posiciones del panel para un tamaño de pantalla dado.
#[derive(Debug, Clone, PartialEq)]
pub struct SetPieceLayout {
    pub scale: f32,
    pub panel: Rect,
    pub goal: Rect,
    pub zones: [Rect; 3],
    /// Línea del repertorio de acciones del motor, debajo de la mira.
    pub actions_line: Rect,
    pub power: Rect,
    pub options: Vec<(SetPieceAction, Rect)>,
    pub targets: Vec<Rect>,
    /// Chips de ejecutores elegibles, en el orden de la vista.
    pub takers: Vec<Rect>,
}

impl SetPieceLayout {
    /// Rectángulo de la zona `zone` del arco.
    pub fn zone(&self, zone: usize) -> Rect {
        self.zones[zone.min(2)]
    }

    /// Hit-test del mouse: qué control cae en `(x, y)`.
    pub fn hit(&self, x: i32, y: i32) -> Option<SetPieceHit> {
        let point = Vec2::new(x as f32, y as f32);
        for (index, rect) in self.takers.iter().enumerate() {
            if rect.contains(point) {
                return Some(SetPieceHit::Taker(index));
            }
        }
        for (index, rect) in self.targets.iter().enumerate() {
            if rect.contains(point) {
                return Some(SetPieceHit::Target(index));
            }
        }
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

/// Calcula el panel para la pantalla actual sin tira de ejecutores.
#[cfg(test)]
pub fn layout(
    width: i32,
    height: i32,
    keeper: bool,
    options: &[SetPieceAction],
    targets: usize,
    device_lines: usize,
) -> SetPieceLayout {
    layout_with_takers(width, height, keeper, options, targets, 0, device_lines)
}

/// Calcula el panel para la pantalla actual, con `takers` ejecutores
/// elegibles en la tira inferior.
pub fn layout_with_takers(
    width: i32,
    height: i32,
    keeper: bool,
    options: &[SetPieceAction],
    targets: usize,
    takers: usize,
    device_lines: usize,
) -> SetPieceLayout {
    let scale = ui_scale(width, height);
    let p = |value: i32| ((value as f32) * scale).round() as i32;
    let lines = device_lines.clamp(1, 3) as i32;

    let panel_w = p(1232).min(width - p(24)).max(p(520));
    // Un renglón más que antes: el repertorio de acciones del motor va debajo
    // de la mira, sin pisar el pie con las teclas.
    // Un renglón extra para la tira de ejecutores (si hay elegibles).
    let taker_row = if takers > 0 { p(26) } else { 0 };
    let panel_h = p(162 + (lines - 1) * 10) + taker_row;
    let panel_x = (width - panel_w) / 2;
    let panel_y = height - panel_h - p(34);
    let panel = rect(panel_x, panel_y, panel_w, panel_h);

    let inner_x = panel_x + p(14);
    let inner_w = panel_w - p(28);
    let content_y = panel_y + p(44);
    let lines_h = lines * p(10);
    let footer_y = panel_y + panel_h - p(8) - lines_h;
    let main_h = (footer_y - taker_row - p(6) - content_y).max(p(40));

    let goal_w = if keeper { p(420) } else { p(190) };
    let goal_h = p(52).min(main_h - p(12)).max(p(24));
    let goal = rect(inner_x, content_y, goal_w, goal_h);
    let zones = split_goal(goal);
    let actions_line = rect(
        inner_x,
        goal.max.y as i32 + p(10),
        inner_w,
        text::text_height(1),
    );

    let col_x = inner_x + goal_w + p(16);
    let power_w = p(180);
    let power = if keeper {
        empty_rect()
    } else {
        rect(col_x, content_y + p(14), power_w, p(12))
    };

    let options_x = if keeper {
        col_x
    } else {
        col_x + power_w + p(18)
    };
    let options_w = p(280);
    let option_h = p(24);
    let mut option_rects = Vec::new();
    if !options.is_empty() {
        let count = options.len() as i32;
        let gap = p(8);
        let each = (options_w - gap * (count - 1)) / count;
        for index in 0..count {
            option_rects.push(rect(
                options_x + index * (each + gap),
                content_y + p(6),
                each,
                option_h,
            ));
        }
    }

    let targets_x = if keeper {
        col_x
    } else {
        options_x + options_w + p(18)
    };
    let targets_w = (inner_x + inner_w - targets_x).max(p(90));
    let cols = if targets_w >= p(330) { 2 } else { 1 };
    let rows = if targets == 0 {
        0
    } else {
        targets.div_ceil(cols)
    };
    let gap = p(6);
    let chip_w = (targets_w - gap * (cols as i32 - 1)) / cols as i32;
    let chip_h = p(15);
    let mut target_rects = Vec::new();
    for index in 0..targets {
        let col = index % cols;
        let row = index / cols;
        target_rects.push(rect(
            targets_x + col as i32 * (chip_w + gap),
            content_y + p(13) + row as i32 * (chip_h + p(2)),
            chip_w,
            chip_h,
        ));
    }
    let _ = rows;

    // Tira de ejecutores entre el contenido y el pie: cada chip es clickeable.
    let mut taker_rects = Vec::new();
    if takers > 0 {
        let strip_y = footer_y - taker_row + p(8);
        let gap = p(4);
        let chip_w = ((inner_w - gap * (takers as i32 - 1)) / takers as i32).max(p(28));
        for index in 0..takers {
            taker_rects.push(rect(
                inner_x + index as i32 * (chip_w + gap),
                strip_y,
                chip_w,
                p(16),
            ));
        }
    }

    SetPieceLayout {
        scale,
        panel,
        goal,
        zones,
        actions_line,
        power,
        options: option_rects
            .into_iter()
            .zip(options.iter().copied())
            .map(|(rect, action)| (action, rect))
            .collect(),
        targets: target_rects,
        takers: taker_rects,
    }
}

fn split_goal(goal: Rect) -> [Rect; 3] {
    let zone_w = goal.width() / 3.0;
    [
        rect(
            goal.min.x as i32,
            goal.min.y as i32,
            zone_w as i32,
            goal.height() as i32,
        ),
        rect(
            (goal.min.x + zone_w) as i32,
            goal.min.y as i32,
            zone_w as i32,
            goal.height() as i32,
        ),
        rect(
            (goal.min.x + zone_w * 2.0) as i32,
            goal.min.y as i32,
            zone_w as i32,
            goal.height() as i32,
        ),
    ]
}

// ---------------------------------------------------------------------------
// Dibujo del panel
// ---------------------------------------------------------------------------

/// Dibuja el panel completo de la pelota parada.
pub fn draw(
    fb: &mut Framebuffer,
    view: &SetPieceView,
    layout: &SetPieceLayout,
    profile: ControlProfile,
) -> Option<usize> {
    let scale = layout.scale;
    let title_scale = if scale >= 0.7 { 2 } else { 1 };
    let panel = layout.panel;
    let (px, py) = (panel.min.x as i32, panel.min.y as i32);
    let (pw, ph) = (panel.width() as i32, panel.height() as i32);
    fb.fill_rounded_rect(px, py, pw, ph, 10, PANEL_BG);
    fb.draw_rect(px, py, pw, ph, PANEL_EDGE);
    // Franja superior con el color de la jugada.
    let tint = kind_tint(view.kind);
    fb.fill_rect(px + 1, py + 1, pw - 2, 3, tint);

    let pad = (14.0 * scale).round() as i32;
    let header_y = py + (8.0 * scale).round() as i32;
    // Título y rol.
    text::draw_text(
        fb,
        px + pad,
        header_y,
        view.title,
        Color::WHITE,
        title_scale,
    );
    let title_w = text::text_width(view.title, title_scale);
    let role = match view.role {
        SetPieceRoleView::Shooter => "EJECUTÁS",
        SetPieceRoleView::Keeper => "ARQUERO",
    };
    let role_color = match view.role {
        SetPieceRoleView::Shooter => AIM,
        SetPieceRoleView::Keeper => KEEPER,
    };
    let role_x = px + pad + title_w + (10.0 * scale) as i32;
    let role_w = text::text_width(role, 1);
    fb.fill_rounded_rect(
        role_x - 4,
        header_y - 2,
        role_w + 8,
        text::text_height(1) + 4,
        3,
        role_color.shade(0.3),
    );
    text::draw_text(fb, role_x, header_y, role, role_color, 1);
    // Temporizador a la derecha.
    let timer = view.timer_label();
    let timer_scale = if scale >= 0.7 { 2 } else { 1 };
    let timer_x = px + pw - pad - text::text_width(&timer, timer_scale);
    let timer_color = timer_color(view.timer_fraction());
    text::draw_text(fb, timer_x, header_y, &timer, timer_color, timer_scale);
    // Un solo tiempo en pantalla: el número grande de arriba. La barra de
    // abajo muestra el avance de la ventana (que se cierra sola), sin repetir
    // los segundos en otro texto.
    // Explicación de la jugada entre el rol y el temporizador.
    let subtitle_x = role_x + text::text_width(role, 1) + (12.0 * scale) as i32;
    let subtitle_w = timer_x - subtitle_x - (10.0 * scale) as i32;
    if subtitle_w > (40.0 * scale) as i32 {
        let subtitle = text::truncate(view.subtitle, subtitle_w, 1);
        text::draw_text(fb, subtitle_x, header_y, &subtitle, MUTED, 1);
    }

    // Barra del temporizador.
    let bar_y = py + (26.0 * scale).round() as i32;
    let bar_w = pw - pad * 2;
    fb.fill_rect(
        px + pad,
        bar_y,
        bar_w,
        (5.0 * scale).max(2.0) as i32,
        Color::rgb(24, 34, 42),
    );
    fb.fill_rect(
        px + pad,
        bar_y,
        (bar_w as f32 * view.timer_fraction()) as i32,
        (5.0 * scale).max(2.0) as i32,
        timer_color,
    );

    // Quién ejecuta y a qué distancia.
    let content_y = py + (44.0 * scale).round() as i32;
    let keeper_note = view
        .rival_keeper
        .as_ref()
        .map(|keeper| match view.role {
            SetPieceRoleView::Shooter => format!(" · arquero rival: {keeper}"),
            SetPieceRoleView::Keeper => format!(" · vos al arco: {keeper}"),
        })
        .unwrap_or_default();
    let taker_line = text::truncate(
        &format!(
            "{} · {} · a {:.0} m del arco{}",
            view.taker, view.taker_detail, view.distance_to_goal, keeper_note
        ),
        (layout.panel.width() as i32) - pad * 2,
        1,
    );
    text::draw_text(
        fb,
        px + pad,
        content_y - (9.0 * scale) as i32,
        &taker_line,
        SOFT,
        1,
    );

    let nearest = view.nearest_target();
    draw_goal(fb, view, layout);
    draw_zone_caption(fb, view, layout);
    draw_engine_actions(fb, view, layout);
    draw_power(fb, view, layout);
    draw_options(fb, view, layout, profile);
    draw_targets(fb, view, layout, nearest);
    draw_takers(fb, view, layout, profile);
    draw_footer(fb, view, layout, profile);
    nearest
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

fn draw_goal(fb: &mut Framebuffer, view: &SetPieceView, layout: &SetPieceLayout) {
    let goal = layout.goal;
    let (gx, gy) = (goal.min.x as i32, goal.min.y as i32);
    let (gw, gh) = (goal.width() as i32, goal.height() as i32);
    fb.fill_rect(gx, gy, gw, gh, PANEL_INNER);

    let zone = layout.zone(view.zone);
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
    // Red.
    let grid = (10.0 * layout.scale).max(4.0) as i32;
    for x in (gx..gx + gw).step_by(grid as usize) {
        fb.draw_line(x, gy, x, gy + gh, Color::rgb(30, 48, 58));
    }
    for y in (gy..gy + gh).step_by(grid as usize) {
        fb.draw_line(gx, y, gx + gw, y, Color::rgb(30, 48, 58));
    }
    fb.draw_rect(gx, gy, gw, gh, Color::rgb(228, 238, 238));
    for index in 1..3 {
        let divider = layout.zone(index);
        fb.draw_line(
            divider.min.x as i32,
            gy,
            divider.min.x as i32,
            gy + gh,
            Color::rgb(56, 80, 92),
        );
    }

    // Etiquetas de cada zona del arco: la grilla se lee, no se adivina.
    for (index, label) in ["IZQ", "CENTRO", "DER"].iter().enumerate() {
        let zone = layout.zone(index);
        if zone.width() < (text::text_width(label, 1) + 6) as f32 {
            continue;
        }
        let active = view.zone == index;
        text::draw_text_centered(
            fb,
            zone.center().x as i32,
            gy + gh - text::text_height(1) - 1,
            label,
            if active {
                AIM
            } else {
                Color::rgb(70, 96, 110)
            },
            1,
        );
    }

    // Retícula en la posición real de la mira dentro del arco (el centro de la
    // zona iluminada es sólo una referencia).
    let cx = gx + (gw as f32 * view.aim_marker_fraction()) as i32;
    let cy = gy + gh / 2;
    let radius = (7.0 * layout.scale).max(3.0) as i32;
    if view.role == SetPieceRoleView::Keeper {
        fb.fill_circle(cx, cy, radius, KEEPER);
        fb.draw_line(cx, cy + radius, cx - radius, cy + radius * 2, KEEPER);
        fb.draw_line(cx, cy + radius, cx + radius, cy + radius * 2, KEEPER);
    } else {
        fb.draw_circle(cx, cy, radius, AIM);
        fb.draw_line(cx - radius * 2, cy, cx + radius * 2, cy, AIM);
        fb.draw_line(cx, cy - radius * 2, cx, cy + radius * 2, AIM);
    }
}

fn draw_zone_caption(fb: &mut Framebuffer, view: &SetPieceView, layout: &SetPieceLayout) {
    let goal = layout.goal;
    let caption = if view.role == SetPieceRoleView::Keeper {
        format!("Palo: {}", view.zone_label)
    } else if view.kind == RestartKind::Penalty {
        format!("Palo: {}", view.zone_label)
    } else {
        format!(
            "Mira: {:+.0}° · {}",
            view.aim_offset_degrees(),
            view.zone_label
        )
    };
    text::draw_text(
        fb,
        goal.min.x as i32,
        goal.max.y as i32 + (3.0 * layout.scale) as i32,
        &caption,
        AIM,
        1,
    );
}

/// Repertorio del motor en una línea: cada acción con su tecla, la
/// recomendada destacada y las no disponibles apagadas.
fn draw_engine_actions(fb: &mut Framebuffer, view: &SetPieceView, layout: &SetPieceLayout) {
    if view.engine_actions.is_empty() {
        return;
    }
    let line = layout.actions_line;
    let y = line.min.y as i32;
    let mut x = line.min.x as i32;
    let right = line.max.x as i32;
    for action in &view.engine_actions {
        if x >= right {
            break;
        }
        let color = if !action.available {
            Color::rgb(96, 108, 116)
        } else if action.highlighted {
            AIM
        } else {
            SOFT
        };
        // Tecla en un chip, como en el resto del HUD.
        let key_w = text::text_width(action.key, 1) + 5;
        let key_bg = if action.highlighted && action.available {
            AIM.shade(0.35)
        } else {
            CARD
        };
        fb.fill_rounded_rect(
            x,
            y - 1,
            key_w,
            text::text_height(1) + 2,
            2,
            key_bg,
        );
        text::draw_text(fb, x + 2, y, action.key, color, 1);
        x += key_w + 3;
        let room = right - x;
        if room < 12 {
            break;
        }
        let label = if action.requires_touch {
            format!("{} (tocar)", action.label)
        } else {
            action.label.to_string()
        };
        let fitted = text::truncate(&label, room, 1);
        text::draw_text(fb, x, y, &fitted, color, 1);
        x += text::text_width(&fitted, 1) + 8;
    }
}

fn draw_power(fb: &mut Framebuffer, view: &SetPieceView, layout: &SetPieceLayout) {
    let bar = layout.power;
    if bar.width() <= 0.0 {
        return;
    }
    let (bx, by) = (bar.min.x as i32, bar.min.y as i32);
    let (bw, bh) = (bar.width() as i32, bar.height() as i32);
    // Qué hace la potencia en esta jugada, no sólo cuánto vale.
    let label = text::truncate(&view.power_explanation(), bw.max(80), 1);
    text::draw_text(fb, bx, by - (12.0 * layout.scale) as i32, &label, MUTED, 1);
    fb.fill_rounded_rect(bx, by, bw, bh, 4, Color::rgb(18, 26, 34));
    let fill = if view.power_matters {
        (bw as f32 * view.power.clamp(0.0, 1.0)) as i32
    } else {
        0
    };
    if fill > 0 {
        let tint = POWER_LOW.lerp(POWER_HIGH, view.power.clamp(0.0, 1.0));
        fb.fill_rect(bx + 2, by + 2, fill.max(0), bh - 4, tint);
    }
    // Marcas de 25%.
    for quarter in 1..4 {
        let x = bx + bw * quarter / 4;
        fb.draw_line(x, by, x, by + bh, Color::rgb(10, 16, 22));
    }
    let hint = if view.power_matters {
        if view.charging {
            "soltá para patear"
        } else {
            "mantené remate para cargar"
        }
    } else {
        "la mira define el centro"
    };
    text::draw_text(
        fb,
        bx,
        by + bh + (3.0 * layout.scale) as i32,
        hint,
        MUTED,
        1,
    );
}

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
        let tint = match action {
            SetPieceAction::Shoot => SHOOT,
            SetPieceAction::Pass => PASS,
        };
        // Tecla del dispositivo activo: teclado si hay, si no el botón del pad.
        let key = match (action, view.devices.keyboard) {
            (SetPieceAction::Shoot, true) => profile.key_shoot_label(),
            (SetPieceAction::Pass, true) => profile.key_pass_label(),
            (SetPieceAction::Shoot, false) => match profile {
                ControlProfile::Pes => "X",
                ControlProfile::Classic => "B",
            },
            (SetPieceAction::Pass, false) => "A",
        };
        if option.enabled {
            fb.fill_rounded_rect(x, y, w, h, 5, tint);
            fb.draw_rect(x, y, w, h, tint.lerp(Color::WHITE, 0.5));
            let label = format!("{key} · {}", option.label);
            let fitted = text::truncate(&label, w - 8, 1);
            text::draw_text_centered(
                fb,
                x + w / 2,
                y + h / 2 - text::text_height(1) / 2,
                &fitted,
                Color::WHITE,
                1,
            );
        } else {
            // Deshabilitada: se sigue viendo el botón, apagado y con el motivo,
            // para que no parezca que la jugada no tiene esa opción.
            fb.fill_rounded_rect(x, y, w, h, 5, Color::rgb(20, 26, 32));
            fb.draw_rect(x, y, w, h, Color::rgb(48, 60, 68));
            let label = text::truncate(&format!("{key} · {}", option.label), w - 10, 1);
            text::draw_text(fb, x + 6, y + 3, &label, MUTED, 1);
            let reason = text::truncate(option.reason, w - 10, 1);
            text::draw_text(fb, x + 6, y + 12, &reason, Color::rgb(126, 142, 152), 1);
        }
    }
}

fn draw_targets(
    fb: &mut Framebuffer,
    view: &SetPieceView,
    layout: &SetPieceLayout,
    nearest: Option<usize>,
) {
    if layout.targets.is_empty() {
        return;
    }
    let header = if view.role == SetPieceRoleView::Keeper || view.kind == RestartKind::Penalty {
        "ELEGÍ ZONA (Q/E)"
    } else {
        "DESTINOS (Q/E)"
    };
    text::draw_text(
        fb,
        layout.targets[0].min.x as i32,
        layout.targets[0].min.y as i32 - (11.0 * layout.scale).max(9.0) as i32,
        header,
        MUTED,
        1,
    );
    for (index, (target, rect)) in view.targets.iter().zip(layout.targets.iter()).enumerate() {
        let (x, y) = (rect.min.x as i32, rect.min.y as i32);
        let (w, h) = (rect.width() as i32, rect.height() as i32);
        let active = nearest == Some(index);
        let bg = if active { Color::rgb(52, 48, 18) } else { CARD };
        fb.fill_rounded_rect(x, y, w, h, 3, bg);
        fb.draw_rect(
            x,
            y,
            w,
            h,
            if active {
                TARGET_ACTIVE
            } else {
                Color::rgb(38, 54, 66)
            },
        );
        let dot = if active { TARGET_ACTIVE } else { TARGET };
        fb.fill_circle(x + 6, y + h / 2, (2.5 * layout.scale).max(2.0) as i32, dot);
        let label = text::truncate(&target.label, w - 34, 1);
        text::draw_text(
            fb,
            x + 12,
            y + h / 2 - text::text_height(1) / 2,
            &label,
            SOFT,
            1,
        );
        let detail = text::truncate(&target.detail, w - text::text_width(&label, 1) - 30, 1);
        if !detail.is_empty() {
            text::draw_text(
                fb,
                x + w - text::text_width(&detail, 1) - 4,
                y + h / 2 - text::text_height(1) / 2,
                &detail,
                MUTED,
                1,
            );
        }
    }
}

/// Tira de ejecutores elegibles: el actual resaltado, cada uno con su puntaje
/// en la habilidad que importa. Los chips son clickeables (ver
/// [`SetPieceHit::Taker`]).
fn draw_takers(
    fb: &mut Framebuffer,
    view: &SetPieceView,
    layout: &SetPieceLayout,
    profile: ControlProfile,
) {
    if layout.takers.is_empty() {
        return;
    }
    let first = layout.takers[0];
    let header = if view.taker_can_change {
        match view.devices {
            SetPieceDevices { gamepad: true, .. } => format!(
                "EJECUTOR · R/F o {} cambiar · click elegir",
                profile.pad_shoulder_label()
            ),
            _ => "EJECUTOR · R/F cambiar · click elegir".to_string(),
        }
    } else {
        "EJECUTOR".to_string()
    };
    text::draw_text(
        fb,
        first.min.x as i32,
        first.min.y as i32 - text::text_height(1) - 2,
        &text::truncate(&header, layout.panel.width() as i32, 1),
        MUTED,
        1,
    );
    for (taker, rect) in view.takers.iter().zip(layout.takers.iter()) {
        let (x, y) = (rect.min.x as i32, rect.min.y as i32);
        let (w, h) = (rect.width() as i32, rect.height() as i32);
        let (bg, border, label_color) = if taker.is_current {
            (AIM.shade(0.28), AIM, Color::WHITE)
        } else if taker.is_goalkeeper {
            (Color::rgb(20, 38, 48), Color::rgb(48, 92, 116), SOFT)
        } else {
            (CARD, Color::rgb(38, 54, 66), MUTED)
        };
        fb.fill_rounded_rect(x, y, w, h, 3, bg);
        fb.draw_rect(x, y, w, h, border);
        let label = text::truncate(&taker.chip_label(), w - 6, 1);
        text::draw_text(
            fb,
            x + 3,
            y + h / 2 - text::text_height(1) / 2,
            &label,
            label_color,
            1,
        );
    }
}

fn draw_footer(
    fb: &mut Framebuffer,
    view: &SetPieceView,
    layout: &SetPieceLayout,
    profile: ControlProfile,
) {
    let lines = view.devices.lines(profile, view.role);
    let mut y = layout.panel.max.y as i32
        - (8.0 * layout.scale) as i32
        - lines.len() as i32 * (10.0 * layout.scale).round() as i32;
    for line in lines {
        let line = text::truncate(
            &line,
            (layout.panel.width() as i32) - (28.0 * layout.scale) as i32,
            1,
        );
        text::draw_text(
            fb,
            layout.panel.min.x as i32 + (14.0 * layout.scale) as i32,
            y,
            &line,
            MUTED,
            1,
        );
        y += (10.0 * layout.scale).round() as i32;
    }
    // Cancelar a la derecha del pie.
    let cancel = "Esc: pausa";
    text::draw_text(
        fb,
        layout.panel.max.x as i32 - (14.0 * layout.scale) as i32 - text::text_width(cancel, 1),
        layout.panel.max.y as i32 - (18.0 * layout.scale) as i32,
        cancel,
        MUTED,
        1,
    );
}

// ---------------------------------------------------------------------------
// Mira sobre la cancha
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
    let target = Vec2::new(
        goal_x,
        (pitch.width / 2.0 + lateral * 3.2)
            .clamp(pitch.width / 2.0 - 3.4, pitch.width / 2.0 + 3.4),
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
    fb.draw_circle(x1, y1, 10, Color::rgb(20, 22, 10));
    fb.draw_circle(x1, y1, 8, AIM);
    fb.fill_circle(x1, y1, 2, AIM);
    fb.draw_line_thick(x1 - 14, y1, x1 + 14, y1, 2, AIM);
    fb.draw_line_thick(x1, y1 - 14, x1, y1 + 14, 2, AIM);
    // Distancia sobre el punto medio de la línea.
    let (mx, my) = ((x0 + x1) / 2, (y0 + y1) / 2);
    let distance = from.distance(to);
    let label = format!("{distance:.0} m");
    let label_w = text::text_width(&label, 1);
    fb.fill_rounded_rect(
        mx - label_w / 2 - 3,
        my - 9,
        label_w + 6,
        text::text_height(1) + 4,
        3,
        Color::rgb(20, 22, 10),
    );
    text::draw_text(fb, mx - label_w / 2, my - 6, &label, AIM, 1);
}

/// Números de los destinos sobre la cancha; el más cercano a la mira resalta.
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
        let radius = if active { 10 } else { 8 };
        fb.fill_circle(px, py, radius, Color::rgb(8, 16, 20));
        fb.draw_circle(px, py, radius, color);
        let number = format!("{}", index + 1);
        text::draw_text_centered(fb, px, py - text::text_height(1) / 2, &number, color, 1);
        if active {
            let label = text::truncate(&target.label, 110, 1);
            fb.fill_rounded_rect(
                px - text::text_width(&label, 1) / 2 - 2,
                py + radius + 3,
                text::text_width(&label, 1) + 4,
                text::text_height(1) + 2,
                2,
                Color::rgb(8, 16, 20),
            );
            text::draw_text_centered(fb, px, py + radius + 4, &label, color, 1);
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
    use rb_sim::geometry::{PITCH_LENGTH, PITCH_WIDTH};
    use rb_data::{CompetitionRules, World};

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
        let aim = Vec2::new(1.0, 0.4);
        let goal = attacking_goal(attacking_dir);
        let zone = rb_ui::zone_for_lateral(rb_ui::screen_lateral(aim.y, attacking_dir));
        SetPieceView {
            kind,
            role,
            title: rb_ui::kind_label(kind),
            subtitle: play_hint(kind, role),
            taker: "#10 GÓMEZ".to_string(),
            taker_detail: "LOCAL · P1".to_string(),
            rival_keeper: Some("#1 RIVAL".to_string()),
            remaining: 5.5,
            total: 8.0,
            aim,
            aim_target: aim_target(kind, ball, aim, 0.7, attacking_dir),
            power: 0.7,
            charging: false,
            power_matters: power_matters(kind, role),
            zone,
            zone_label: rb_ui::zone_label(zone),
            keeper_dive: Vec2::ZERO,
            options: options_for(kind, role, ball.distance(goal)),
            engine_actions: if role == SetPieceRoleView::Keeper {
                Vec::new()
            } else {
                engine_actions(&rb_sim::options_for_restart(
                    kind,
                    ball.distance(goal),
                    false,
                ))
            },
            targets: (0..3)
                .map(|zone| SetPieceTargetHint {
                    label: rb_ui::zone_label(zone).to_string(),
                    detail: "a 12 m".to_string(),
                    world: Vec2::new(goal.x, PITCH_WIDTH / 2.0 + zone as f32 - 1.0),
                    lateral: Some(zone as f32 - 1.0),
                })
                .collect(),
            takers: if role == SetPieceRoleView::Keeper {
                Vec::new()
            } else {
                vec![
                    SetPieceTakerHint {
                        index: 8,
                        label: "#10 GÓMEZ".to_string(),
                        skill: "pase",
                        rating: 88,
                        is_current: true,
                        is_goalkeeper: false,
                    },
                    SetPieceTakerHint {
                        index: 4,
                        label: "#4 PÉREZ".to_string(),
                        skill: "pase",
                        rating: 74,
                        is_current: false,
                        is_goalkeeper: false,
                    },
                ]
            },
            taker_can_change: role == SetPieceRoleView::Shooter,
            devices: SetPieceDevices::ALL,
        distance_to_goal: ball.distance(goal),
        ball,
        attacking_dir,
        pitch: PitchGeometry::STANDARD,
    }
    }

    const TWO_ACTIONS: [SetPieceAction; 2] = [SetPieceAction::Shoot, SetPieceAction::Pass];

    fn actions(view: &SetPieceView) -> Vec<SetPieceAction> {
        view.options.iter().map(|option| option.action).collect()
    }

    #[test]
    fn every_restart_has_title_hint_and_options() {
        for kind in [
            RestartKind::Kickoff,
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            assert!(!rb_ui::kind_label(kind).is_empty());
            for role in [SetPieceRoleView::Shooter, SetPieceRoleView::Keeper] {
                assert!(!play_hint(kind, role).is_empty());
            }
            let options = options_for(kind, SetPieceRoleView::Shooter, 20.0);
            assert!(!options.is_empty(), "{kind:?} sin opciones");
            assert!(options.iter().all(|option| !option.label.is_empty()));
            // Arquero: no hay botones de remate/pase.
            assert!(options_for(kind, SetPieceRoleView::Keeper, 20.0).is_empty());
        }
    }

    #[test]
    fn every_option_is_shown_and_disabled_ones_explain_why() {
        let kinds = [
            RestartKind::Kickoff,
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ];
        for kind in kinds {
            for option in options_for(kind, SetPieceRoleView::Shooter, 30.0) {
                assert!(!option.label.is_empty(), "{kind:?}");
                if option.enabled {
                    assert!(option.reason.is_empty(), "{kind:?}: {:?}", option.action);
                } else {
                    // Deshabilitada: siempre dice por qué.
                    assert!(!option.reason.is_empty(), "{kind:?}: {:?}", option.action);
                }
            }
        }
        // El penal se define con el remate: el botón de pase se ve apagado.
        let penalty = options_for(RestartKind::Penalty, SetPieceRoleView::Shooter, 11.0);
        assert!(penalty
            .iter()
            .any(|option| option.action == SetPieceAction::Pass && !option.enabled));
        // Un tiro libre ofrece las dos acciones.
        let free = options_for(RestartKind::FreeKick, SetPieceRoleView::Shooter, 20.0);
        assert!(free.iter().all(|option| option.enabled));
    }

    #[test]
    fn view_exposes_every_engine_action_with_its_key() {
        let free = preview_view(RestartKind::FreeKick, SetPieceRoleView::Shooter);
        let labels: Vec<&str> = free
            .engine_actions
            .iter()
            .map(|action| action.label)
            .collect();
        assert!(labels.iter().any(|label| label.contains("Remate")));
        assert!(labels.iter().any(|label| label.contains("Centro")));
        assert!(labels.iter().any(|label| label.contains("Pase")));
        assert!(free.engine_actions.iter().all(|action| !action.key.is_empty()));
        // El córner expone una sola acción: el centro.
        let corner = preview_view(RestartKind::Corner, SetPieceRoleView::Shooter);
        assert_eq!(corner.engine_actions.len(), 1);
        // El arquero de un penal no ve acciones de pateador.
        let keeper = preview_view(RestartKind::Penalty, SetPieceRoleView::Keeper);
        assert!(keeper.engine_actions.is_empty());
    }

    #[test]
    fn aim_marker_stays_inside_the_highlighted_zone() {
        let layout = layout(1280, 720, false, &TWO_ACTIONS, 3, 2);
        for lateral in [-1.0f32, -0.6, 0.0, 0.6, 1.0] {
            let mut view = preview_view(RestartKind::FreeKick, SetPieceRoleView::Shooter);
            view.aim = Vec2::new(1.0, lateral);
            let fraction = view.aim_marker_fraction();
            assert!((0.0..=1.0).contains(&fraction));
            // La zona que resalta el panel es la misma en la que cae la mira.
            let zone =
                rb_ui::zone_for_lateral(rb_ui::screen_lateral(lateral, view.attacking_dir));
            let rect = layout.zone(zone);
            let marker_x = layout.goal.min.x + layout.goal.width() * fraction;
            assert!(
                marker_x >= rect.min.x - 1.0 && marker_x <= rect.max.x + 1.0,
                "lateral {lateral}: mira en {marker_x} fuera de {rect:?}"
            );
        }
    }

    #[test]
    fn power_explanation_says_what_it_changes() {
        let corner = preview_view(RestartKind::Corner, SetPieceRoleView::Shooter);
        assert!(!corner.power_matters);
        assert!(corner
            .power_explanation()
            .to_lowercase()
            .contains("mira"));
        let free = preview_view(RestartKind::FreeKick, SetPieceRoleView::Shooter);
        assert!(free.power_matters);
        assert!(free.power_explanation().contains('%'));
        assert!(free.power_explanation().contains(power_effect(RestartKind::FreeKick)));
        for kind in [
            RestartKind::Kickoff,
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            assert!(!power_effect(kind).is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn timer_has_a_single_readout() {
        let view = preview_view(RestartKind::FreeKick, SetPieceRoleView::Shooter);
        let label = view.timer_label();
        // Un solo número con su unidad: no hay un segundo "auto en X s".
        assert_eq!(label.matches('s').count(), 1, "{label}");
        assert!(label.chars().any(|c| c.is_ascii_digit()));
    }

    #[test]
    fn free_kick_switches_from_shot_to_cross_with_distance() {
        let near = options_for(RestartKind::FreeKick, SetPieceRoleView::Shooter, 18.0);
        assert_eq!(near[0].label, "Remate al arco");
        let far = options_for(RestartKind::FreeKick, SetPieceRoleView::Shooter, 55.0);
        assert_eq!(far[0].label, "Centro al área");
        // El pase sigue disponible en ambos.
        assert!(near
            .iter()
            .any(|option| option.action == SetPieceAction::Pass));
        assert!(far
            .iter()
            .any(|option| option.action == SetPieceAction::Pass));
    }

    #[test]
    fn corner_and_penalty_do_not_use_power() {
        assert!(!power_matters(
            RestartKind::Corner,
            SetPieceRoleView::Shooter
        ));
        assert!(!power_matters(
            RestartKind::Penalty,
            SetPieceRoleView::Keeper
        ));
        for kind in [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            assert!(power_matters(kind, SetPieceRoleView::Shooter), "{kind:?}");
        }
    }

    #[test]
    fn aim_target_follows_each_play_geometry() {
        let ball = Vec2::new(80.0, 34.0);
        let aim = Vec2::new(1.0, 0.5);
        // El lateral y el saque de arco escalan con la potencia.
        let soft = aim_target(RestartKind::ThrowIn, ball, aim, 0.2, 1.0);
        let hard = aim_target(RestartKind::ThrowIn, ball, aim, 0.9, 1.0);
        assert!(ball.distance(hard) > ball.distance(soft));
        // Nunca sale de la cancha.
        for kind in [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::FreeKick,
            RestartKind::Corner,
            RestartKind::Penalty,
        ] {
            for aim in [
                Vec2::new(-1.0, -1.0),
                Vec2::new(1.0, 1.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(1.0, 0.0),
            ] {
                let target = aim_target(kind, ball, aim, 1.0, 1.0);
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
        // Un penal apunta al arco.
        let penalty = aim_target(RestartKind::Penalty, ball, aim, 0.7, 1.0);
        assert!((penalty.x - PITCH_LENGTH).abs() < 0.01);
        // Un córner desde el otro lado apunta al arco contrario.
        let other = aim_target(RestartKind::Corner, Vec2::new(4.0, 0.0), aim, 0.7, -1.0);
        assert!(other.x < 10.0);
    }

    #[test]
    fn aim_offset_is_relative_to_the_attack_direction() {
        let mut view = preview_view(RestartKind::FreeKick, SetPieceRoleView::Shooter);
        view.attacking_dir = 1.0;
        view.aim = Vec2::new(1.0, 0.0);
        assert!(view.aim_offset_degrees().abs() < 0.01);
        view.aim = Vec2::new(1.0, 1.0);
        assert!(view.aim_offset_degrees() > 40.0);
        // Atacando al otro lado, la misma mira se mide contra -x.
        view.attacking_dir = -1.0;
        view.aim = Vec2::new(-1.0, 0.0);
        assert!(view.aim_offset_degrees().abs() < 0.01);
        view.aim = Vec2::new(-1.0, 1.0);
        assert!(view.aim_offset_degrees() < -40.0);
    }

    #[test]
    fn layout_option_actions_follow_the_view_order() {
        for kind in [
            RestartKind::ThrowIn,
            RestartKind::GoalKick,
            RestartKind::Corner,
            RestartKind::FreeKick,
            RestartKind::Penalty,
        ] {
            let view = preview_view(kind, SetPieceRoleView::Shooter);
            let expected = actions(&view);
            let layout = layout(1280, 720, false, &expected, view.targets.len(), 1);
            let drawn: Vec<SetPieceAction> =
                layout.options.iter().map(|(action, _)| *action).collect();
            assert_eq!(drawn, expected, "{kind:?}");
        }
    }

    #[test]
    fn device_lines_describe_controls_and_fit_two_lines() {
        let all = SetPieceDevices::ALL.lines(ControlProfile::Classic, SetPieceRoleView::Shooter);
        assert_eq!(all.len(), 2);
        assert!(all[0].contains("TECLADO") && all[0].contains("MOUSE"));
        assert!(all[1].contains("GAMEPAD"));
        let km = SetPieceDevices::keyboard_and_mouse()
            .lines(ControlProfile::Pes, SetPieceRoleView::Shooter);
        assert_eq!(km.len(), 1);
        assert!(km[0].contains("flechas"));
        assert!(!km[0].contains("GAMEPAD"));
        // El arquero ve las teclas de la estirada, no las del remate.
        let keeper = SetPieceDevices::ALL.lines(ControlProfile::Classic, SetPieceRoleView::Keeper);
        assert!(keeper.iter().any(|line| line.contains("palo")));
        assert!(!keeper.iter().any(|line| line.contains("remate (mantener)")));
        // Siempre hay algo que mostrar.
        let none = SetPieceDevices {
            keyboard: false,
            gamepad: false,
            mouse: false,
        }
        .lines(ControlProfile::Classic, SetPieceRoleView::Shooter);
        assert_eq!(none.len(), 1);
        assert!(!none[0].is_empty());
    }

    #[test]
    fn layout_puts_every_control_inside_the_panel() {
        for (width, height) in [(640, 360), (1280, 720), (1920, 1080)] {
            for keeper in [false, true] {
                let layout = layout(width, height, keeper, &TWO_ACTIONS, 4, 2);
                assert!(layout.panel.width() > 0.0);
                assert!(layout.panel.max.x <= width as f32);
                assert!(layout.panel.max.y <= height as f32);
                assert!(layout.panel.min.y >= 0.0);
                for rect in [layout.goal, layout.power]
                    .into_iter()
                    .chain(layout.options.iter().map(|(_, rect)| *rect))
                    .chain(layout.targets.iter().copied())
                {
                    if rect.width() <= 0.0 {
                        continue;
                    }
                    assert!(
                        layout.panel.contains(rect.center()),
                        "{width}x{height} keeper={keeper}: {rect:?} fuera del panel"
                    );
                }
                for zone in 0..3 {
                    assert!(layout.goal.contains(layout.zone(zone).center()));
                }
            }
        }
    }

    #[test]
    fn layout_hit_tests_targets_options_power_and_zones() {
        let layout = layout(1280, 720, false, &TWO_ACTIONS, 4, 2);
        // Destinos.
        for (index, rect) in layout.targets.iter().enumerate() {
            assert_eq!(
                layout.hit(rect.center().x as i32, rect.center().y as i32),
                Some(SetPieceHit::Target(index))
            );
        }
        // Botones.
        for (action, rect) in &layout.options {
            assert_eq!(
                layout.hit(rect.center().x as i32, rect.center().y as i32),
                Some(SetPieceHit::Action(*action))
            );
        }
        // Barra de potencia: extremos y centro.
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
        // Zonas del arco.
        for zone in 0..3 {
            let rect = layout.zone(zone);
            assert_eq!(
                layout.hit(rect.center().x as i32, rect.center().y as i32),
                Some(SetPieceHit::Zone(zone))
            );
        }
        // Fuera del panel no hay control.
        assert_eq!(layout.hit(2, 2), None);
    }

    #[test]
    fn layout_grows_with_device_lines_and_never_overlaps_options() {
        let short = layout(1280, 720, false, &TWO_ACTIONS, 4, 1);
        let tall = layout(1280, 720, false, &TWO_ACTIONS, 4, 3);
        assert!(tall.panel.height() > short.panel.height());
        // Los botones no se pisan entre sí ni con la barra de potencia.
        let layout = layout(1280, 720, false, &TWO_ACTIONS, 4, 2);
        assert!(!layout.options[0].1.contains(layout.options[1].1.center()));
        assert!(!layout.power.contains(layout.options[0].1.center()));
    }

    #[test]
    fn actions_line_fits_between_the_goal_and_the_footer() {
        for (width, height) in [(640, 360), (1280, 720), (1920, 1080)] {
            for lines in 1..=3 {
                let layout = layout(width, height, false, &TWO_ACTIONS, 4, lines);
                assert!(
                    layout.actions_line.min.y > layout.goal.max.y,
                    "{width}x{height}: el repertorio pisa la mira"
                );
                assert!(
                    layout.panel.contains(layout.actions_line.center()),
                    "{width}x{height}: repertorio fuera del panel"
                );
                // El pie con las teclas arranca más abajo: no se pisan.
                let footer_y = layout.panel.max.y as i32
                    - (8.0 * layout.scale) as i32
                    - lines as i32 * (10.0 * layout.scale).round() as i32;
                assert!(
                    (layout.actions_line.max.y as i32) < footer_y,
                    "{width}x{height} con {lines} líneas: {} vs {footer_y}",
                    layout.actions_line.max.y
                );
            }
        }
    }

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
                let layout = layout(
                    1280,
                    720,
                    role == SetPieceRoleView::Keeper,
                    &actions(&view),
                    view.targets.len(),
                    2,
                );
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
        let layout = layout(1280, 720, false, &actions(&view), view.targets.len(), 2);
        let mut first = Framebuffer::new(1280, 720);
        let mut second = Framebuffer::new(1280, 720);
        draw(&mut first, &view, &layout, ControlProfile::Classic);
        draw(&mut second, &view, &layout, ControlProfile::Classic);
        assert_eq!(first.pixels(), second.pixels());
    }

    #[test]
    fn view_reads_a_running_penalty_from_the_engine() {
        let engine = penalty_engine(0);
        let view =
            SetPieceView::from_engine(&engine, Some(0), 0.6, SetPieceDevices::keyboard_and_mouse())
                .expect("penal en curso");
        assert_eq!(view.kind, RestartKind::Penalty);
        assert_eq!(view.role, SetPieceRoleView::Shooter);
        assert!(view.title.contains("PENAL"));
        assert!(view.taker.starts_with('#'));
        assert!(view.rival_keeper.is_some());
        assert!(
            view.charging,
            "la potencia cargada manda sobre la confirmada"
        );
        assert!(view.power > 0.5);
        assert_eq!(view.targets.len(), 3);
        assert!(view.nearest_target().is_some());
        assert!(view.timer_fraction() > 0.0 && view.timer_fraction() <= 1.0);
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
                label: "Primer palo".to_string(),
                detail: "#9".to_string(),
                world: Vec2::new(PITCH_LENGTH - 5.0, 30.0),
                lateral: None,
            },
            SetPieceTargetHint {
                label: "Segundo palo".to_string(),
                detail: "#4".to_string(),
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

    // --- Ejecutor de la pelota parada -----------------------------------

    #[test]
    fn takers_list_the_eligible_players_with_the_current_one_marked() {
        let mut engine = penalty_engine(0);
        let view =
            SetPieceView::from_engine(&engine, Some(0), 0.0, SetPieceDevices::all())
                .expect("penal en curso");
        assert!(view.taker_can_change, "el humano ejecuta y puede cambiar");
        assert!(view.takers.len() >= 2, "hay varios elegibles");
        assert_eq!(
            view.takers.iter().filter(|taker| taker.is_current).count(),
            1,
            "un solo ejecutor actual"
        );
        // El motor los ordena por la habilidad relevante, mejor primero.
        assert!(view
            .takers
            .windows(2)
            .all(|pair| pair[0].rating >= pair[1].rating));
        for taker in &view.takers {
            assert!(!taker.label.is_empty());
            assert!(!taker.skill.is_empty());
            assert!(taker.chip_label().contains(&taker.rating.to_string()));
            assert!(taker.full_label().contains(taker.skill));
        }
        // Elegir otro cambia el ejecutor y el balón queda a su pie.
        let other = view
            .takers
            .iter()
            .find(|taker| !taker.is_current)
            .map(|taker| taker.index)
            .expect("otro elegible");
        assert!(engine.select_set_piece_taker(other));
        let view =
            SetPieceView::from_engine(&engine, Some(0), 0.0, SetPieceDevices::all())
                .expect("penal en curso");
        assert_eq!(
            view.takers
                .iter()
                .find(|taker| taker.is_current)
                .map(|taker| taker.index),
            Some(other)
        );
        assert_eq!(engine.ball.owner.map(|owner| owner.player), Some(other));
        // El arquero que ataja no ve la tira de ejecutores.
        let keeper_engine = penalty_engine(1);
        let keeper_view = SetPieceView::from_engine(
            &keeper_engine,
            Some(1),
            0.0,
            SetPieceDevices::all(),
        )
        .expect("penal en curso");
        assert!(keeper_view.takers.is_empty());
        assert!(!keeper_view.taker_can_change);
    }

    #[test]
    fn taker_chips_have_layout_and_are_clickable() {
        let view = preview_view(RestartKind::FreeKick, SetPieceRoleView::Shooter);
        let layout = layout_with_takers(
            1280,
            720,
            false,
            &actions(&view),
            view.targets.len(),
            view.takers.len(),
            2,
        );
        assert_eq!(layout.takers.len(), view.takers.len());
        for (index, chip) in layout.takers.iter().enumerate() {
            assert!(layout.panel.contains(chip.center()));
            assert_eq!(
                layout.hit(chip.center().x as i32, chip.center().y as i32),
                Some(SetPieceHit::Taker(index))
            );
        }
        // Sin ejecutores no hay tira y el panel no reserva ese alto.
        let bare = layout_with_takers(
            1280,
            720,
            false,
            &actions(&view),
            view.targets.len(),
            0,
            2,
        );
        assert!(bare.takers.is_empty());
        assert!(bare.panel.height() < layout.panel.height());
    }

    #[test]
    fn taker_strip_draws_inside_the_panel() {
        let view = preview_view(RestartKind::FreeKick, SetPieceRoleView::Shooter);
        let layout = layout_with_takers(
            1280,
            720,
            false,
            &actions(&view),
            view.targets.len(),
            view.takers.len(),
            2,
        );
        let mut fb = Framebuffer::new(1280, 720);
        fb.clear(Color::BLACK);
        draw(&mut fb, &view, &layout, ControlProfile::Classic);
        for chip in &layout.takers {
            let (x, y) = (chip.center().x as usize, chip.center().y as usize);
            assert_ne!(fb.pixels()[y * 1280 + x], 0, "el chip se dibuja");
        }
        // Determinista.
        let mut again = Framebuffer::new(1280, 720);
        again.clear(Color::BLACK);
        draw(&mut again, &view, &layout, ControlProfile::Classic);
        assert_eq!(fb.pixels(), again.pixels());
    }
}
