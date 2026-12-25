//! Acciones de PES que se suman al motor: pared (uno-dos), variedades de centro
//! y de pase, amagues, control cerrado, filigranas con el stick derecho,
//! supercancelación, presión del segundo jugador, cambio dirigido, juego del
//! arquero y apuntado manual.
//!
//! Es un submódulo de [`crate::engine`] para poder usar los campos privados del
//! motor sin exponerlos. Todas las acciones son deterministas: dependen del
//! estado y del RNG del partido (semilla fija).
//!
//! Resumen de mecánicas, condiciones y contadores:
//!
//! | Acción | Entrada | Efecto | Condición / cooldown |
//! |---|---|---|---|
//! | Pared | `one_two` | Pase al compañero; al recibir, devolución automática al que arranca (`run_timer`, `burst_timer`) | El portador debe tener balón y un compañero elegible; la pared caduca a los 2.4 s |
//! | Centro raso | `pass_kind = CrossLow` | Balón raso al área buscando al que llega | Cualquiera con balón |
//! | Centro anticipado | `pass_kind = CrossEarly` | Balón bombeado con comba al espacio del que llega | Cualquiera con balón |
//! | Pase bombeado medido | `pass_kind = Lofted` | Arco calculado para caer en el destinatario | Cualquiera con balón |
//! | Pase conducido | `pass_kind = Driven` | Pase raso y fuerte | Cualquiera con balón |
//! | Amague | `fake` | Frena el gesto (`kick_timer`), da burst y cambia el objetivo | Portador con balón; anula el remate/pase de ese paso |
//! | Control cerrado | `closed_control` | Pisa el balón; o prepara un primer toque más seguro | Sin balón arma una ventana de 0.7 s |
//! | Freno en seco | `stop` | Clava el cuerpo y mira hacia la dirección pedida | Cualquier jugador |
//! | Filigrana | `skill` + `skill_dir` | Elástica (adelante), amague lateral (costado) o ruleta (atrás) | Portador; incrementa `skill_moves` |
//! | Supercancelación | `super_cancel` | Corta barrida/gesto/salto/estirada y permite moverse | Sólo cuenta si había animación |
//! | Segundo jugador | `second_press` | Otro compañero presiona al portador rival | Equipo humano con compañero en cancha; 2 s |
//! | Cambio dirigido | `switch` + `move_dir` | Elige al compañero en esa dirección | Sin dirección vuelve al cambio cíclico |
//! | Arquero (manos) | `keeper_action` | Volea, mano rasa, al hueco o suelta al piso | Sólo el arquero con el balón; liberación de 0.8-1 s antes de poder retomarla (Ley 12) |
//! | Salida del arquero | `keeper_action = Rush` | Abandona el arco e intercepta | Sin balón; no pasa de mitad de cancha |
//! | Apuntado manual | `manual_aim` | El pase/tiro sigue al stick en vez del receptor automático | Portador con dirección distinta de cero |
//!
//! Las acciones que tocan el balón pasan por el mismo camino que el resto del
//! motor: doble toque del ejecutor de un reinicio, foto de offside en el toque,
//! mano y reglas del balón se siguen aplicando. El arquero que suelta la pelota
//! no puede volver a tomarla con las manos hasta que otro jugador la toque.

use crate::assist::AssistLevel;
use crate::input::{KeeperAction, PassKind};

use super::*;

/// Pared pendiente: el que abrió la pared espera la devolución.
#[derive(Debug, Clone, Copy)]
pub(super) struct OneTwo {
    pub team: usize,
    pub initiator: usize,
    pub receiver: usize,
    /// Segundos restantes para concretar la devolución.
    pub timer: f32,
}

/// Presión pedida al segundo jugador.
#[derive(Debug, Clone, Copy)]
pub(super) struct SecondPress {
    pub player: usize,
    pub timer: f32,
}

/// Filigrana elegida según la dirección del stick derecho.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SkillMove {
    /// Elástica: toque hacia adelante con salida por afuera.
    Elastica,
    /// Amague lateral: el cuerpo va a un lado y la pelota al otro.
    LateralFeint,
    /// Ruleta básica: giro de 180° con el balón pegado.
    Roulette,
}

/// Aumento máximo de potencia de un pase con el botón cargado al máximo.
pub(super) const PASS_POWER_MAX_BONUS: f32 = 0.5;

/// Factor de potencia de un pase según la carga del botón (0..1).
///
/// Sin carga (0) el pase sale con la fuerza calibrada a la distancia del
/// receptor; con la carga completa sale hasta un 50 % más fuerte, es decir más
/// rápido y más largo, como el medidor de pase de PES. Un valor no finito no
/// altera el pase.
pub(super) fn pass_power_scale(pass_power: f32) -> f32 {
    if !pass_power.is_finite() {
        return 1.0;
    }
    1.0 + pass_power.clamp(0.0, 1.0) * PASS_POWER_MAX_BONUS
}

impl MatchEngine {
    // -----------------------------------------------------------------
    // Estado de acciones que duran varios pasos
    // -----------------------------------------------------------------

    /// Avanza los temporizadores de pared, segundo jugador y liberación del
    /// arquero. Lo llama [`MatchEngine::update_ai`] en cada paso.
    pub(super) fn tick_action_state(&mut self, dt: f32) {
        self.update_one_two(dt);
        for slot in 0..MAX_HUMAN_SLOTS {
            if let Some(mut press) = self.second_press[slot] {
                press.timer -= dt;
                self.second_press[slot] = if press.timer > 0.0 { Some(press) } else { None };
            }
        }
        for team in 0..2 {
            self.keeper_release[team] = (self.keeper_release[team] - dt).max(0.0);
        }
    }

    /// Resuelve la pared pendiente: el compañero devuelve automáticamente al
    /// que se desmarcó. Si el balón se pierde o pasa el tiempo, se cancela.
    fn update_one_two(&mut self, dt: f32) {
        let Some(mut pending) = self.one_two.take() else {
            return;
        };
        pending.timer -= dt;
        if pending.timer <= 0.0 {
            self.teams[pending.team].players[pending.initiator].run_timer = 0.0;
            return;
        }
        let Some(owner) = self.ball.owner else {
            // La pelota viaja: la pared sigue pendiente.
            self.one_two = Some(pending);
            return;
        };
        if owner.team != pending.team {
            // Se perdió la posesión.
            return;
        }
        if owner.player == pending.receiver {
            // Devolución automática al que se desmarcó.
            let initiator = pending.initiator;
            let receiver = pending.receiver;
            let target = {
                let runner = &self.teams[pending.team].players[initiator];
                self.pitch.clamp_to_pitch(
                    runner.pos
                        + runner.vel * 0.4
                        + Vec2::new(self.teams[pending.team].attacking_dir * 2.0, 0.0),
                )
            };
            self.pass_to(
                PlayerRef {
                    team: pending.team,
                    player: receiver,
                },
                target,
                Some(initiator),
                true,
            );
            let runner = &mut self.teams[pending.team].players[initiator];
            runner.run_timer = 1.0;
            runner.burst_timer = 0.3;
            return;
        }
        if owner.player == pending.initiator {
            // El iniciador recuperó la pelota por su cuenta: la pared terminó.
            return;
        }
        self.one_two = Some(pending);
    }

    /// El segundo jugador pedido va a presionar al portador rival. Cada ranura
    /// humana puede pedir el suyo; nunca se pisa a un jugador controlado por
    /// otro humano.
    pub(super) fn apply_second_press(&mut self) {
        let point = self
            .ball
            .owner
            .map(|o| self.teams[o.team].players[o.player].pos)
            .unwrap_or(self.ball.pos);
        for slot in 0..MAX_HUMAN_SLOTS {
            let Some(press) = self.second_press[slot] else {
                continue;
            };
            let Some(team) = self.human_team_slot(slot) else {
                self.second_press[slot] = None;
                continue;
            };
            let player = press.player;
            if player >= self.teams[team].players.len()
                || !self.teams[team].players[player].on_pitch
                || self.teams[team].players[player].sent_off
            {
                self.second_press[slot] = None;
                continue;
            }
            let target = self.pitch.clamp_to_pitch(point);
            let p = &mut self.teams[team].players[player];
            p.target = target;
            p.sprint = true;
            p.decision_timer = p.decision_timer.max(0.15);
        }
    }

    /// Un arquero que acaba de soltar la pelota no puede volver a tomarla con
    /// las manos hasta que la toque otro jugador (Ley 12).
    pub(super) fn keeper_can_claim(&self, team: usize) -> bool {
        self.keeper_release[team] <= 0.0
    }

    // -----------------------------------------------------------------
    // Pared (uno-dos)
    // -----------------------------------------------------------------

    /// Pared: pase al compañero y devolución automática al que se desmarca.
    /// Devuelve `false` si no había con quién pared.
    pub(super) fn one_two_pass(&mut self, owner: PlayerRef, direction: Vec2) -> bool {
        let team = owner.team;
        let passer = owner.player;
        let receiver = if direction.length_sq() > 0.01 {
            self.best_pass_option_towards(team, passer, direction, true)
        } else {
            self.best_pass_option(team, passer, true)
        };
        let Some(receiver) = receiver else {
            return false;
        };
        let mate_pos = {
            let mate = &self.teams[team].players[receiver];
            self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.25)
        };
        self.pass_to(owner, mate_pos, Some(receiver), true);
        self.one_two = Some(OneTwo {
            team,
            initiator: passer,
            receiver,
            timer: 2.4,
        });
        self.start_one_two_run(team, passer);
        self.stats.one_twos[team] += 1;
        true
    }

    /// El que abrió la pared arranca al espacio (sin pasarse de la línea de
    /// offside, para que la devolución sea jugable).
    fn start_one_two_run(&mut self, team: usize, runner: usize) {
        let dir = self.teams[team].attacking_dir;
        let pos = self.teams[team].players[runner].pos;
        let line = self.opponent_offside_line(team);
        let mut target = self.pitch.clamp_to_pitch(pos + Vec2::new(dir * 12.0, 0.0));
        if dir > 0.0 {
            target.x = target.x.min((line - 0.5).max(1.0));
        } else {
            target.x = target.x.max((line + 0.5).min(self.pitch.length - 1.0));
        }
        let p = &mut self.teams[team].players[runner];
        p.target = target;
        p.run_timer = 2.2;
        p.burst_timer = 0.4;
        p.sprint = true;
    }

    // -----------------------------------------------------------------
    // Pases y centros
    // -----------------------------------------------------------------

    /// Pase del jugador humano: contextual o con la variante elegida.
    ///
    /// `pass_power` es la carga del botón de pase (0..1, ver
    /// [`pass_power_scale`]): 0 es el pase calibrado según la distancia al
    /// receptor y 1 el más fuerte.
    pub(super) fn human_pass(
        &mut self,
        owner: PlayerRef,
        direction: Vec2,
        kind: PassKind,
        manual_aim: bool,
        pass_power: f32,
    ) {
        let team = owner.team;
        // Saque del medio (Ley 8): el primer toque debe ir hacia el arco rival.
        if self.kickoff_first_touch
            && self.restart_kind == RestartKind::Kickoff
            && self.restart_team == team
        {
            let dir = self.teams[team].attacking_dir;
            let aim = direction.normalized_or(Vec2::new(dir, 0.0));
            if aim.x * dir <= 0.0 {
                self.kickoff_live(team);
                return;
            }
            self.kickoff_first_touch = false;
        }
        let passer = owner.player;
        let power_scale = pass_power_scale(pass_power);
        if manual_aim && direction.length_sq() > 0.01 {
            self.manual_pass(owner, direction, kind, power_scale);
            return;
        }
        match kind {
            PassKind::CrossLow => {
                self.cross_low(owner);
                return;
            }
            PassKind::CrossEarly => {
                self.cross_early(owner);
                return;
            }
            _ => {}
        }
        // El nivel de asistencia decide cómo se elige al receptor; en Manual
        // (o cuando la dirección no da un receptor confiable) el pase sale
        // apuntado a mano con el stick.
        let receiver = match self.pass_choice(team, passer, direction) {
            Some(PassChoice::Assisted(index)) => index,
            Some(PassChoice::Manual) => {
                self.manual_pass(owner, direction, kind, power_scale);
                return;
            }
            // Sin receptor asistido, el botón de pase no se pierde: sale
            // apuntado a la dirección del stick (o al frente).
            None => {
                self.manual_pass(owner, direction, kind, power_scale);
                return;
            }
        };
        let mate_pos = {
            let mate = &self.teams[team].players[receiver];
            self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.35)
        };
        match kind {
            PassKind::Auto => {
                self.pass_to_with_power(owner, mate_pos, Some(receiver), true, power_scale)
            }
            PassKind::Ground => {
                let from = self.teams[team].players[passer].pos;
                let distance = from.distance(mate_pos);
                let power = (Self::ground_pass_power(distance) * power_scale).min(33.0);
                self.kick_ball(owner, mate_pos, power, 0.0, true, Some(receiver));
            }
            PassKind::Lofted => self.measured_lofted_pass(owner, mate_pos, Some(receiver)),
            PassKind::Driven => self.driven_pass(owner, mate_pos, Some(receiver), power_scale),
            PassKind::CrossLow | PassKind::CrossEarly => {}
        }
    }

    /// Pase apuntado a mano: la dirección del stick manda sobre el receptor
    /// automático (se busca igual a un compañero alineado para darle ventaja).
    fn manual_pass(
        &mut self,
        owner: PlayerRef,
        direction: Vec2,
        kind: PassKind,
        power_scale: f32,
    ) {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        // Sin dirección de stick (p. ej. el portador ya orientado al costado),
        // el pase sigue hacia donde mira el jugador, no hacia el arco rival:
        // antes caía al frente recto aunque el cuerpo apuntara a otro lado.
        let facing = self.teams[team].players[owner.player].facing;
        let fallback = if facing.length_sq() > 0.01 {
            facing
        } else {
            Vec2::new(self.teams[team].attacking_dir, 0.0)
        };
        let aim = direction.normalized_or(fallback);
        let receiver = self.manual_pass_receiver(team, owner.player, aim);
        // Con un compañero alineado, el pase va a sus pies (o un poco adelante
        // de su carrera), no a un punto fijo a 22 m: antes el balón pasaba de
        // largo por encima del receptor y era casi imposible que lo controlara.
        let target = match receiver {
            Some(index) => {
                let mate = &self.teams[team].players[index];
                self.pitch
                    .clamp_to_pitch(mate.pos + mate.vel * 0.3)
            }
            None => self.pitch.clamp_to_pitch(pos + aim * 22.0),
        };
        match kind {
            PassKind::Driven => self.driven_pass(owner, target, receiver, power_scale),
            PassKind::Lofted => self.measured_lofted_pass(owner, target, receiver),
            PassKind::CrossLow => self.cross_low(owner),
            PassKind::CrossEarly => self.cross_early(owner),
            _ => {
                let distance = pos.distance(target);
                let power = (Self::ground_pass_power(distance) * power_scale).min(33.0);
                self.kick_ball(owner, target, power, 0.0, true, receiver);
            }
        }
    }

    /// Pase bombeado medido: el arco se calcula para caer en el destino.
    fn measured_lofted_pass(&mut self, owner: PlayerRef, target: Vec2, receiver: Option<usize>) {
        let from = self.teams[owner.team].players[owner.player].pos;
        let distance = from.distance(target);
        let apex = (1.6 + distance * 0.055).clamp(2.0, 5.0);
        self.arc_kick(owner, target, apex, true, receiver);
    }

    /// Pase conducido: raso, fuerte y con poca elevación.
    fn driven_pass(
        &mut self,
        owner: PlayerRef,
        target: Vec2,
        receiver: Option<usize>,
        power_scale: f32,
    ) {
        let from = self.teams[owner.team].players[owner.player].pos;
        let distance = from.distance(target);
        let power = ((14.0 + distance * 0.75).clamp(16.0, 32.0) * power_scale).min(33.0);
        let lift = if distance > 22.0 { 0.5 } else { 0.1 };
        self.kick_ball(owner, target, power, lift, true, receiver);
    }

    /// Centro raso: al pie del compañero que llega al área.
    fn cross_low(&mut self, owner: PlayerRef) {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        let box_center = self.penalty_spot_point(side);
        // Atacantes dentro del área al momento del centro: la misma medida en
        // todas las variantes de centro.
        let (in_box, _) = self.cross_box_presence(team, owner.player);
        self.stats.cross_box_attackers[team] += in_box as u32;
        let (target, receiver) = match self.cross_receiver(team, owner.player, side) {
            Some((i, aim)) => (aim, Some(i)),
            None => (box_center, None),
        };
        let distance = pos.distance(target);
        self.start_cross_flight(team, owner.player, target, true);
        self.kick_ball(
            owner,
            target,
            (distance * 0.62).clamp(9.0, 20.0),
            0.12,
            true,
            receiver,
        );
        self.ball.spin = if pos.y < target.y { 2.0 } else { -2.0 };
        self.stats.low_crosses[team] += 1;
        self.stats.crosses[team] += 1;
    }

    /// Centro anticipado: se juega antes de la línea de fondo, al espacio que
    /// ataca el compañero que llega.
    fn cross_early(&mut self, owner: PlayerRef) {
        let team = owner.team;
        let pos = self.teams[team].players[owner.player].pos;
        let side = geometry::attacking_goal(self.teams[team].attacking_dir);
        let box_center = self.penalty_spot_point(side);
        // El centro anticipado también busca a alguien en el área o entrando a
        // ella; si no hay nadie no tiene sentido (la IA lo exige en `ai_action`).
        let (in_box, _) = self.cross_box_presence(team, owner.player);
        self.stats.cross_box_attackers[team] += in_box as u32;
        let (target, receiver) = match self.cross_receiver(team, owner.player, side) {
            Some((i, aim)) => (aim, Some(i)),
            None => (box_center, None),
        };
        let distance = pos.distance(target);
        let apex = (2.8 + distance * 0.07).clamp(3.2, 5.6);
        self.start_cross_flight(team, owner.player, target, true);
        self.arc_kick(owner, target, apex, true, receiver);
        self.ball.spin = if pos.y < target.y { 4.5 } else { -4.5 };
        self.stats.early_crosses[team] += 1;
        self.stats.crosses[team] += 1;
    }

    // -----------------------------------------------------------------
    // Amagues, control cerrado y freno
    // -----------------------------------------------------------------

    /// Amague de tiro/pase: el gesto arranca y se frena, sin golpear el balón,
    /// y el jugador puede salir hacia otra dirección con el burst.
    pub(super) fn fake_gesture(&mut self, owner: PlayerRef, direction: Vec2) -> bool {
        if self.ball.owner != Some(owner) {
            return false;
        }
        let team = owner.team;
        let index = owner.player;
        let pos = self.teams[team].players[index].pos;
        let facing = self.teams[team].players[index]
            .facing
            .normalized_or(Vec2::X);
        let dir = if direction.length_sq() > 0.01 {
            direction.normalized_or(facing)
        } else {
            facing
        };
        let p = &mut self.teams[team].players[index];
        // La animación queda a medio gesto: no hay remate ni pase.
        p.kick_timer = p.kick_timer.max(0.2);
        p.burst_timer = 0.3;
        p.facing = dir;
        p.target = self.pitch.clamp_to_pitch(pos + dir * 6.0);
        p.sprint = true;
        self.stats.fake_shots[team] += 1;
        true
    }

    /// Pisar la pelota / control cerrado: clava el balón y frena al portador.
    /// Sin pelota, deja preparado un primer toque más seguro.
    pub(super) fn step_on_ball(&mut self, owner: PlayerRef) {
        let team = owner.team;
        let index = owner.player;
        if self.ball.owner != Some(owner) {
            self.teams[team].players[index].close_control_timer = 0.7;
            return;
        }
        let p = &mut self.teams[team].players[index];
        p.vel = p.vel * 0.15;
        p.target = p.pos;
        p.sprint = false;
        p.shielding = true;
        p.close_control_timer = 0.4;
        self.ball.velocity = Vec2::ZERO;
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
    }

    /// Freno en seco: se clava mirando hacia la dirección pedida.
    pub(super) fn brake_player(&mut self, team: usize, index: usize, direction: Vec2) {
        let p = &mut self.teams[team].players[index];
        p.target = p.pos;
        p.sprint = false;
        p.burst_timer = 0.0;
        p.vel = p.vel * 0.3;
        if direction.length_sq() > 0.01 {
            p.facing = direction.normalized_or(p.facing);
        }
    }

    /// Consume la ventana de control cerrado del que recibe la pelota.
    pub(super) fn close_control_receiving(&mut self, team: usize, index: usize) -> bool {
        let p = &mut self.teams[team].players[index];
        if p.close_control_timer > 0.0 {
            p.close_control_timer = 0.0;
            true
        } else {
            false
        }
    }

    // -----------------------------------------------------------------
    // Filigranas con el stick derecho
    // -----------------------------------------------------------------

    /// Elige y ejecuta la filigrana según la dirección del stick derecho
    /// respecto del cuerpo: adelante = elástica, al costado = amague lateral,
    /// atrás = ruleta.
    pub(super) fn skill_move(&mut self, owner: PlayerRef, direction: Vec2) -> SkillMove {
        let team = owner.team;
        let index = owner.player;
        let pos = self.teams[team].players[index].pos;
        let facing = self.teams[team].players[index]
            .facing
            .normalized_or(Vec2::X);
        let dir = if direction.length_sq() > 0.01 {
            direction.normalized_or(facing)
        } else {
            facing
        };
        let forward = dir.dot(facing);
        let lateral = dir.dot(facing.perp());
        let kind = if forward < -0.25 {
            SkillMove::Roulette
        } else if lateral.abs() > forward.abs() + 0.1 {
            SkillMove::LateralFeint
        } else {
            SkillMove::Elastica
        };
        let dribbling = self.teams[team].players[index].attributes.dribbling as f32;
        match kind {
            SkillMove::Elastica => {
                let push = (6.0 + dribbling / 16.0).clamp(6.0, 12.5);
                let side = if lateral >= 0.0 { 1.0 } else { -1.0 };
                let kick = dir * push + facing.perp() * (side * 1.5);
                self.ball.kick(kick, 0.0, owner);
                let target = self.pitch.clamp_to_pitch(pos + kick.normalized_or(dir) * 6.5);
                let p = &mut self.teams[team].players[index];
                p.burst_timer = 0.5;
                p.run_timer = 0.5;
                p.kick_timer = 0.3;
                p.facing = dir;
                p.target = target;
            }
            SkillMove::LateralFeint => {
                let side = if lateral >= 0.0 {
                    facing.perp()
                } else {
                    -facing.perp()
                };
                // El cuerpo amaga a un lado y el balón sale para el otro.
                self.ball.kick(side * 3.0 + facing * 1.4, 0.0, owner);
                let target = self.pitch.clamp_to_pitch(pos - side * 2.6 + facing * 3.2);
                let p = &mut self.teams[team].players[index];
                p.burst_timer = 0.45;
                p.run_timer = 0.4;
                p.kick_timer = 0.25;
                p.facing = (facing - side * 0.7).normalized_or(facing);
                p.target = target;
            }
            SkillMove::Roulette => {
                // Ruleta: el balón acompaña el giro de 180° del cuerpo.
                self.ball
                    .kick_with_spin(facing * 2.0 + facing.perp() * 3.4, 0.0, 7.0, owner);
                let p = &mut self.teams[team].players[index];
                p.burst_timer = 0.5;
                p.run_timer = 0.5;
                p.kick_timer = 0.35;
                p.facing = geometry::rotate_towards(facing, -facing, 2.4);
                let target = self.pitch.clamp_to_pitch(pos + p.facing * 5.0);
                p.target = target;
            }
        }
        self.stats.skill_moves[team] += 1;
        kind
    }

    // -----------------------------------------------------------------
    // Supercancelación
    // -----------------------------------------------------------------

    /// Corta la animación en curso (barrida, gesto de remate, salto, estirada)
    /// para poder moverse libremente en el mismo paso.
    pub(super) fn super_cancel(&mut self, team: usize, index: usize) {
        let p = &mut self.teams[team].players[index];
        let cancelling = p.slide_timer > 0.0
            || p.kick_timer > 0.0
            || p.burst_timer > 0.0
            || p.jump_timer > 0.0
            || p.dive_timer > 0.0;
        if !cancelling {
            return;
        }
        p.slide_timer = 0.0;
        p.kick_timer = 0.0;
        p.burst_timer = 0.0;
        p.jump_timer = 0.0;
        p.dive_timer = 0.0;
        p.vel = p.vel * 0.4;
        self.stats.super_cancels[team] += 1;
    }

    // -----------------------------------------------------------------
    // Segundo jugador y cambio dirigido
    // -----------------------------------------------------------------

    /// Pide al compañero más cercano al balón que presione.
    pub(super) fn request_second_press(&mut self, slot: usize) -> Option<usize> {
        let team = self.human_team_slot(slot)?;
        let point = self
            .ball
            .owner
            .map(|o| self.teams[o.team].players[o.player].pos)
            .unwrap_or(self.ball.pos);
        let controlled = self.controlled_index_slot(slot);
        let candidate = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                p.on_pitch
                    && !p.sent_off
                    && !p.is_goalkeeper()
                    && Some(*i) != controlled
                    && !self.controlled_by_other(slot, team, *i)
            })
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_sq(point)
                    .partial_cmp(&b.pos.distance_sq(point))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)?;
        self.second_press[slot] = Some(SecondPress {
            player: candidate,
            timer: 2.0,
        });
        self.stats.second_presses[team] += 1;
        Some(candidate)
    }

    /// Cambio de jugador dirigido (estilo PES): elige al compañero más cercano
    /// al balón en la dirección del stick desde el jugador actual, sin pisar a
    /// otro humano. La dirección tiene prioridad sobre la cercanía: un jugador
    /// un poco más lejos pero bien alineado gana sobre uno muy cercano pero
    /// lateral. El arquero solo es elegible si tiene el balón o está fuera del
    /// área.
    pub(super) fn switch_controlled_towards(&mut self, slot: usize, direction: Vec2) -> bool {
        let Some(team) = self.human_team_slot(slot) else {
            return false;
        };
        let aim = direction.normalized_or(Vec2::X);
        let current = self.controlled_index_slot(slot);
        let origin = current
            .map(|i| self.teams[team].players[i].pos)
            .unwrap_or(self.ball.pos);
        let ball = self.ball.pos;
        let level = self.assist.switch_player;
        let mut best: Option<(usize, f32)> = None;
        for (i, p) in self.teams[team].players.iter().enumerate() {
            if !p.on_pitch
                || p.sent_off
                || Some(i) == current
                || self.controlled_by_other(slot, team, i)
            {
                continue;
            }
            // El arquero solo es válido si tiene el balón o está fuera del área.
            if p.is_goalkeeper() {
                let has_ball = self.ball.owner.map(|o| o.team == team && o.player == i).unwrap_or(false);
                let in_box = self.pitch.in_penalty_area(self.ball.pos, self.defending_goal_side(team));
                let out_of_area = !in_box || p.pos.distance(self.ball.pos) > 4.0;
                if !has_ball && !out_of_area {
                    continue;
                }
            }
            let delta = p.pos - origin;
            let distance = delta.length();
            if distance < 0.5 {
                continue;
            }
            let alignment = delta.normalized_or(aim).dot(aim);
            let threshold = match level {
                // Manual: solo dirección, umbral bajo para no bloquear.
                AssistLevel::Manual => 0.25,
                // Semi: dirección pesa fuerte, umbral medio.
                AssistLevel::Semi => 0.35,
                // Automático: ignora dirección, ir al más cercano al balón.
                AssistLevel::Automatico => -1.0,
            };
            if alignment < threshold {
                continue;
            }
            // Score: alineación pesada, luego cercanía al balón como desempate.
            // En PES, un jugador bien alineado gana aunque esté un poco más lejos.
            let score = match level {
                AssistLevel::Manual => alignment,
                AssistLevel::Semi => alignment * 15.0 - distance * 0.08,
                // Automático: el más cercano al balón (no al origen), ignorando
                // la dirección.
                AssistLevel::Automatico => -p.pos.distance(ball),
            };
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        let Some((index, _)) = best else {
            return false;
        };
        if let Some(human) = self.humans[slot].as_mut() {
            human.controlled = Some(index);
        }
        true
    }

    // -----------------------------------------------------------------
    // Juego del arquero
    // -----------------------------------------------------------------

    /// Acción de arquero pedida por el humano. `direction` y `power` son la
    /// dirección y la potencia elegidas (0..1): el saque no sale solo, el
    /// jugador decide a dónde y con cuánta fuerza. Devuelve `true` si la ejecutó.
    pub(super) fn keeper_action(
        &mut self,
        team: usize,
        index: usize,
        action: KeeperAction,
        direction: Vec2,
        power: f32,
    ) -> bool {
        let is_keeper = self.teams[team].players[index].is_goalkeeper()
            || self.teams[team].goalkeeper_index() == Some(index);
        if !is_keeper {
            return false;
        }
        let has_ball = self.ball.owner
            == Some(PlayerRef {
                team,
                player: index,
            });
        // Con las manos sólo puede jugar dentro de su área (Ley 12).
        let hands_allowed = self.pitch.in_penalty_area(
            self.teams[team].players[index].pos,
            self.defending_goal_side(team),
        ) && self.keeper_hands_allowed(team);
        match action {
            KeeperAction::Punt => {
                if has_ball {
                    self.keeper_punt(team, index, direction, power);
                    true
                } else {
                    false
                }
            }
            KeeperAction::ThrowShort => {
                if has_ball && hands_allowed {
                    self.keeper_throw_short(team, index, direction, power);
                    true
                } else {
                    false
                }
            }
            KeeperAction::ThrowThrough => {
                if has_ball && hands_allowed {
                    self.keeper_throw_through(team, index, direction, power);
                    true
                } else {
                    false
                }
            }
            KeeperAction::Roll => {
                if has_ball {
                    self.keeper_roll(team, index, direction, power);
                    true
                } else {
                    false
                }
            }
            KeeperAction::Rush => {
                if has_ball {
                    false
                } else {
                    self.keeper_rush(team, index);
                    true
                }
            }
        }
    }

    /// Saque largo de volea: busca un compañero adelantado y le deja el balón
    /// desde el aire. Con dirección del humano apunta hacia allá y con la
    /// potencia elegida regula la fuerza y la altura.
    fn keeper_punt(&mut self, team: usize, keeper: usize, direction: Vec2, power: f32) {
        self.keeper_hold[team] = 0.0;
        let power = power.clamp(0.1, 1.0);
        let pos = self.teams[team].players[keeper].pos;
        let dir = self.teams[team].attacking_dir;
        let (target, receiver) = if direction.length_sq() > 0.01 {
            let aim = direction.normalized_or(Vec2::new(dir, 0.0));
            match self.best_pass_option_towards(team, keeper, aim, true) {
                Some(i) => {
                    let mate = &self.teams[team].players[i];
                    (self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.8), Some(i))
                }
                None => (
                    self.pitch.clamp_to_pitch(pos + aim * (28.0 + power * 30.0)),
                    None,
                ),
            }
        } else {
            let mut best: Option<(usize, f32)> = None;
            for (i, mate) in self.teams[team].players.iter().enumerate() {
                if i == keeper || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                    continue;
                }
                let forward = (mate.pos.x - pos.x) * dir;
                if forward < 5.0 {
                    continue;
                }
                let openness = self.nearest_opponent_distance(team, mate.pos).min(20.0);
                let score = forward * 0.8 + openness;
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((i, score));
                }
            }
            match best {
                Some((i, _)) => {
                    let mate = &self.teams[team].players[i];
                    (self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.8), Some(i))
                }
                None => (
                    self.pitch.clamp_to_pitch(Vec2::new(
                        self.pitch.center().x + dir * 30.0,
                        self.pitch.center().y,
                    )),
                    None,
                ),
            }
        };
        let distance = pos.distance(target);
        let apex = ((3.5 + power * 4.5) + distance * 0.06).clamp(4.0, 11.0);
        self.arc_kick(
            PlayerRef {
                team,
                player: keeper,
            },
            target,
            apex,
            true,
            receiver,
        );
        self.finish_keeper_distribution(team, keeper);
        self.stats.keeper_punts[team] += 1;
    }

    /// Saque raso con la mano al compañero más cercano con línea limpia.
    fn keeper_throw_short(&mut self, team: usize, keeper: usize, direction: Vec2, power: f32) {
        self.keeper_hold[team] = 0.0;
        let power = power.clamp(0.1, 1.0);
        let pos = self.teams[team].players[keeper].pos;
        // Con stick: el saque va hacia donde apunta el humano. Sólo se busca
        // un compañero EN ESA DIRECCIÓN (hacia atrás incluido); si no hay
        // nadie alineado, la pelota sale hacia ese espacio, nunca al mejor
        // compañero de otro lado (antes, apuntar atrás con el arquero
        // terminaba jugándola al frente).
        if direction.length_sq() > 0.01 {
            let aim = direction.normalized_or(Vec2::X);
            let mut best: Option<(usize, f32)> = None;
            for (i, mate) in self.teams[team].players.iter().enumerate() {
                if i == keeper || !mate.on_pitch || mate.sent_off {
                    continue;
                }
                let delta = mate.pos - pos;
                let dist = delta.length();
                if dist < 2.0 || dist > 45.0 {
                    continue;
                }
                let alignment = delta.normalized_or(aim).dot(aim);
                // Fuera del cono de la mira no es el destinatario elegido.
                if alignment < 0.35 {
                    continue;
                }
                let openness = self.nearest_opponent_distance(team, mate.pos).min(14.0);
                let lane = self.pass_lane_clear(team, pos, mate.pos);
                let score = alignment * 30.0 - dist * 0.10 + openness * 0.30
                    + if lane { 4.0 } else { 0.0 };
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((i, score));
                }
            }
            // Jugada hacia atrás: si nadie cae en el cono estricto de la mira,
            // se busca entre los compañeros que están a la altura del arquero o
            // detrás (nunca adelante). Así un defensor cercano recibe el saque
            // atrasado en vez de lanzar el balón hacia el arco propio.
            let dir = self.teams[team].attacking_dir;
            if best.is_none() && aim.x * dir < -0.2 {
                for (i, mate) in self.teams[team].players.iter().enumerate() {
                    if i == keeper || !mate.on_pitch || mate.sent_off {
                        continue;
                    }
                    let delta = mate.pos - pos;
                    let dist = delta.length();
                    if dist < 2.0 || dist > 45.0 || delta.x * dir > 0.5 {
                        continue;
                    }
                    let alignment = delta.normalized_or(aim).dot(aim);
                    let openness = self.nearest_opponent_distance(team, mate.pos).min(14.0);
                    let lane = self.pass_lane_clear(team, pos, mate.pos);
                    let score = alignment * 30.0 - dist * 0.10 + openness * 0.30
                        + if lane { 4.0 } else { 0.0 };
                    if best.map(|(_, s)| score > s).unwrap_or(true) {
                        best = Some((i, score));
                    }
                }
            }
            let (target, receiver) = match best {
                Some((i, _)) => {
                    let mate = &self.teams[team].players[i];
                    (self.pitch.clamp_to_pitch(mate.pos + mate.vel * 0.25), Some(i))
                }
                None => (
                    self.pitch.clamp_to_pitch(pos + aim * (10.0 + power * 14.0)),
                    None,
                ),
            };
            let distance = pos.distance(target);
            let force = (distance * 0.55 + 4.0).clamp(8.0, 18.0) * (0.7 + power * 0.6);
            self.kick_ball(
                PlayerRef {
                    team,
                    player: keeper,
                },
                target,
                force,
                0.8,
                true,
                receiver,
            );
            self.finish_keeper_distribution(team, keeper);
            self.stats.keeper_hand_distributions[team] += 1;
            return;
        }
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == keeper || !mate.on_pitch || mate.sent_off {
                continue;
            }
            let dist = mate.pos.distance(pos);
            if dist > 32.0 || dist < 2.0 {
                continue;
            }
            if !self.pass_lane_clear(team, pos, mate.pos) {
                continue;
            }
            let openness = self.nearest_opponent_distance(team, mate.pos).min(14.0);
            let score = -dist + openness * 0.6;
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        let Some((receiver, _)) = best else {
            self.keeper_punt(team, keeper, direction, power);
            return;
        };
        let mate_pos = self.teams[team].players[receiver].pos;
        let distance = pos.distance(mate_pos);
        let force = (distance * 0.55 + 4.0).clamp(8.0, 18.0) * (0.7 + power * 0.6);
        self.kick_ball(
            PlayerRef {
                team,
                player: keeper,
            },
            mate_pos,
            force,
            0.8,
            true,
            Some(receiver),
        );
        self.finish_keeper_distribution(team, keeper);
        self.stats.keeper_hand_distributions[team] += 1;
    }

    /// Saque al hueco: mano fuerte al espacio del compañero que arranca.
    fn keeper_throw_through(&mut self, team: usize, keeper: usize, direction: Vec2, power: f32) {
        self.keeper_hold[team] = 0.0;
        let power = power.clamp(0.1, 1.0);
        let pos = self.teams[team].players[keeper].pos;
        let dir = self.teams[team].attacking_dir;
        let aim = if direction.length_sq() > 0.01 {
            direction.normalized_or(Vec2::new(dir, 0.0))
        } else {
            Vec2::new(dir, 0.0)
        };
        let mut best: Option<(usize, f32)> = None;
        for (i, mate) in self.teams[team].players.iter().enumerate() {
            if i == keeper || !mate.on_pitch || mate.sent_off || mate.is_goalkeeper() {
                continue;
            }
            let delta = mate.pos - pos;
            let ahead = delta.x * dir;
            if ahead < 5.0 {
                continue;
            }
            let alignment = delta.normalized_or(aim).dot(aim).max(0.0);
            let openness = self.nearest_opponent_distance(team, mate.pos).min(15.0);
            let score = ahead + openness + alignment * 20.0
                + if mate.break_timer > 0.0 { 25.0 } else { 0.0 };
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        let Some((receiver, _)) = best else {
            self.keeper_punt(team, keeper, direction, power);
            return;
        };
        let mate_pos = self.teams[team].players[receiver].pos;
        let target = self.pitch.clamp_to_pitch(
            mate_pos
                + Vec2::new(
                    aim.x * (8.0 + power * 10.0),
                    aim.y * (6.0 + power * 8.0) + self.teams[team].players[receiver].vel.y * 0.5,
                ),
        );
        let distance = pos.distance(target);
        let force = (12.0 + distance * 0.55).clamp(14.0, 26.0) * (0.7 + power * 0.5);
        self.kick_ball(
            PlayerRef {
                team,
                player: keeper,
            },
            target,
            force,
            1.6,
            true,
            Some(receiver),
        );
        self.finish_keeper_distribution(team, keeper);
        self.stats.keeper_hand_distributions[team] += 1;
    }

    /// Suelta el balón al piso: el arquero sigue jugando con el pie y no puede
    /// volver a tomarlo con las manos hasta que otro lo toque.
    pub(super) fn keeper_roll(
        &mut self,
        team: usize,
        keeper: usize,
        direction: Vec2,
        power: f32,
    ) {
        self.keeper_hold[team] = 0.0;
        let power = power.clamp(0.1, 1.0);
        let pos = self.teams[team].players[keeper].pos;
        // El arquero suelta hacia la cancha: nunca hacia su propio arco.
        let facing = self.keeper_field_facing(
            team,
            keeper,
            self.teams[team].players[keeper]
                .facing
                .normalized_or(Vec2::new(self.teams[team].attacking_dir, 0.0)),
        );
        let aim = if direction.length_sq() > 0.01 {
            self.keeper_field_facing(team, keeper, direction.normalized_or(facing))
        } else {
            facing
        };
        let owner = PlayerRef {
            team,
            player: keeper,
        };
        self.ball.owner = None;
        self.ball.pos = self.pitch.clamp_to_pitch(pos + aim * 0.7);
        self.ball.velocity = aim * (1.5 + power * 2.5);
        self.ball.height = 0.0;
        self.ball.vertical_velocity = 0.0;
        self.ball.spin = 0.0;
        self.ball.last_touch = Some(owner);
        let p = &mut self.teams[team].players[keeper];
        p.kick_timer = 0.3;
        p.action_cooldown = 0.4;
        p.facing = aim;
        self.keeper_release[team] = 1.0;
        self.keeper_holding_hands[team] = false;
        self.stats.keeper_hand_distributions[team] += 1;
    }

    /// Salida del arquero: abandona el arco para cortar el balón.
    fn keeper_rush(&mut self, team: usize, keeper: usize) {
        let gk_pos = self.teams[team].players[keeper].pos;
        let speed = self.teams[team].players[keeper].effective_speed();
        let mut target = self.intercept_point(gk_pos, speed);
        // No se pasa de mitad de cancha: si el balón está lejos, achica el arco.
        if self.teams[team].attacking_dir > 0.0 {
            target.x = target.x.min(self.pitch.center().x);
        } else {
            target.x = target.x.max(self.pitch.center().x);
        }
        if gk_pos.distance(self.ball.pos) > 35.0 {
            let goal = self.pitch.goal_center(self.defending_goal_side(team));
            target = goal + (self.ball.pos - goal).normalized_or(Vec2::X) * 4.0;
        }
        let p = &mut self.teams[team].players[keeper];
        p.target = self.pitch.clamp_to_pitch(target);
        p.sprint = true;
        self.stats.keeper_rushes[team] += 1;
    }

    /// Cierre común de los saques del arquero.
    fn finish_keeper_distribution(&mut self, team: usize, keeper: usize) {
        let p = &mut self.teams[team].players[keeper];
        p.kick_timer = p.kick_timer.max(0.3);
        p.action_cooldown = 0.6;
        self.keeper_release[team] = 0.8;
        self.keeper_holding_hands[team] = false;
    }

    /// Variedad de saques con la mano de la IA: corto si hay opción, al hueco si
    /// alguien arranca, o al piso si no hay presión. Devuelve `false` si no aplica.
    pub(super) fn keeper_hand_action(&mut self, team: usize, keeper: usize) -> bool {
        let pos = self.teams[team].players[keeper].pos;
        // Con las manos sólo dentro del área.
        if !self.pitch.in_penalty_area(pos, self.defending_goal_side(team)) {
            return false;
        }
        let pressure = self.nearest_opponent_distance(team, pos);
        let breaking = self.teams[team].players.iter().any(|mate| {
            mate.break_timer > 0.0 && mate.on_pitch && !mate.sent_off && !mate.is_goalkeeper()
        });
        let roll = self.rng.next_f32();
        if pressure < 1.2 && roll < 0.30 {
            self.keeper_roll(team, keeper, Vec2::ZERO, 0.6);
            return true;
        }
        if breaking && roll < 0.60 {
            self.keeper_throw_through(team, keeper, Vec2::ZERO, 0.6);
            return true;
        }
        if pressure < 2.5 && roll < 0.85 {
            self.keeper_throw_short(team, keeper, Vec2::ZERO, 0.6);
            return true;
        }
        false
    }

    // -----------------------------------------------------------------
    // Apuntado manual
    // -----------------------------------------------------------------

    /// Remate apuntado a mano: la dirección del stick fija el palo y el error
    /// se reduce al mínimo.
    pub(super) fn shoot_manual(
        &mut self,
        owner: PlayerRef,
        distance: f32,
        power: f32,
        aim_dir: Vec2,
        kind: ShotKind,
    ) {
        let team = owner.team;
        if self.advantage.as_ref().map(|a| a.team) == Some(team) {
            self.advantage = None;
        }
        let goal = self.attacking_goal(team);
        let from = self.teams[team].players[owner.player].pos;
        let power = power.clamp(0.1, 1.0);
        let (lift, speed) = self.shot_lift_and_speed(distance, power, kind);
        let aim_side = aim_dir.normalized_or(Vec2::X).y.clamp(-1.0, 1.0);
        // El apuntado manual casi no tiene dispersión: manda la dirección. Se
        // proyecta la dirección elegida hasta el arco, así apuntar al palo lleva
        // al palo, apuntar afuera lleva afuera y apuntar para atrás manda el
        // balón para atrás.
        let spread = 0.3 + distance * 0.008;
        let aim = self.aim_point(from, aim_dir, goal);
        let aim = Vec2::new(
            aim.x,
            (aim.y + self.rng.range_f32(-spread, spread)).clamp(0.0, self.pitch.width),
        );
        let spin = -aim_side * (4.0 + power * 6.0);
        let on_target = (aim.y - goal.y).abs() <= self.pitch.goal_width / 2.0
            && (aim.x - goal.x).abs() < 0.5;
        self.stats.shots[team] += 1;
        let gravity = self.effective_physics().gravity.max(0.1);
        if lift * lift / (2.0 * gravity) > 0.5 {
            self.stats.shots_lifted[team] += 1;
        }
        self.teams[team].players[owner.player].shots += 1;
        if on_target {
            self.stats.shots_on_target[team] += 1;
        }
        let player_id = self.player_id(team, owner.player);
        self.event(MatchEventKind::Shot {
            team: self.team_id(team),
            player: player_id,
            on_target,
        });
        self.kick_ball(owner, aim, speed, lift, false, None);
        self.ball.spin = spin;
    }

    // -----------------------------------------------------------------
    // Integración con la IA
    // -----------------------------------------------------------------

    /// Acciones de PES que puede elegir la IA cuando tiene el balón. Devuelve
    /// `true` si hizo algo (y el llamador no debe seguir decidiendo).
    pub(super) fn ai_action(&mut self, owner: PlayerRef, dt: f32) -> bool {
        let team = owner.team;
        let index = owner.player;
        // El arquero con el balón tiene su propio guion de saque.
        if self.teams[team].players[index].is_goalkeeper() {
            return false;
        }
        let pos = self.teams[team].players[index].pos;
        let pressure = self.nearest_opponent_distance(team, pos);
        let dir = self.teams[team].attacking_dir;
        let goal = self.attacking_goal(team);
        let distance = pos.distance(goal);
        let wide = (pos.y - self.pitch.center().y).abs() > WIDE_BALL_OFFSET;
        let in_final_third = (pos.x - self.pitch.center().x) * dir > 20.0;
        let in_middle = (pos.x - self.pitch.center().x) * dir > -10.0;

        // Pared: presionado y con un compañero adelantado.
        if pressure < 5.0 && self.rng.chance(0.55 * dt) && self.one_two_pass(owner, Vec2::ZERO) {
            return true;
        }
        // Centro anticipado desde la banda, antes de la línea de fondo.
        if wide
            && in_middle
            && !in_final_third
            && distance > 28.0
            && self.cross_box_presence(team, owner.player).0 > 0
            && self.rng.chance(0.5 * dt)
        {
            self.cross_early(owner);
            return true;
        }
        // Centro raso cerca de la línea: sólo si hay destinatario en el área,
        // si no es un pelotazo a la nada.
        if wide
            && in_final_third
            && distance < 24.0
            && self.cross_box_presence(team, owner.player).0 > 0
            && self.rng.chance(0.7 * dt)
        {
            self.cross_low(owner);
            return true;
        }
        // Amague con el rival encima: frena el gesto y sale de costado.
        if pressure < 2.5 && self.rng.chance(0.5 * dt) {
            let side = if self.rng.chance(0.5) {
                Vec2::Y
            } else {
                -Vec2::Y
            };
            if self.fake_gesture(owner, side) {
                return true;
            }
        }
        // Filigrana para salir de la marca.
        if pressure < 2.0 && self.rng.chance(0.35 * dt) {
            let lateral = self.rng.range_f32(-1.0, 1.0);
            self.skill_move(owner, Vec2::new(dir, lateral));
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::PlayerInput;
    use rb_data::{CompetitionRules, Position, World};

    /// Partido IA vs IA determinista y acelerado.
    fn engine(seed: u64) -> MatchEngine {
        let world = World::sample();
        let home = *world.teams.keys().next().unwrap();
        let away = *world.teams.keys().nth(1).unwrap();
        let config = MatchConfig {
            home,
            away,
            rules: CompetitionRules::standard(),
            physics: world.physics,
            seed,
        };
        let mut e = MatchEngine::new(&world, config);
        e.set_time_scale(120.0);
        e.phase = MatchPhase::Playing;
        e
    }

    fn clear_pitch(e: &mut MatchEngine) {
        for t in 0..2 {
            for p in e.teams[t].players.iter_mut() {
                p.on_pitch = false;
                p.sent_off = false;
            }
        }
    }

    fn place(e: &mut MatchEngine, team: usize, index: usize, pos: Vec2) {
        let p = &mut e.teams[team].players[index];
        p.on_pitch = true;
        p.sent_off = false;
        p.pos = pos;
        p.target = pos;
        p.vel = Vec2::ZERO;
    }

    // ------------------------------------------------------------------
    // Pared (uno-dos)
    // ------------------------------------------------------------------

    #[test]
    fn one_two_returns_to_the_runner_automatically() {
        let mut e = engine(7);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(40.0, 34.0));
        place(&mut e, 0, 1, Vec2::new(55.0, 34.0));
        place(&mut e, 1, 0, Vec2::new(100.0, 34.0));
        e.teams[0].players[0].facing = Vec2::X;
        e.ball.pos = e.teams[0].players[0].pos;
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        let initiator = PlayerRef { team: 0, player: 0 };

        assert!(e.one_two_pass(initiator, Vec2::ZERO));
        assert_eq!(e.stats.one_twos[0], 1);
        assert!(e.one_two.is_some());
        // El que abrió arranca al espacio.
        assert!(e.teams[0].players[0].run_timer > 0.0);
        assert!(e.teams[0].players[0].target.x > 40.0);

        // El receptor recibe y devuelve automáticamente.
        let receiver = e.one_two.unwrap().receiver;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: receiver,
        });
        e.ball.pos = e.teams[0].players[receiver].pos;
        e.ball.velocity = Vec2::ZERO;
        e.update_one_two(1.0 / 60.0);

        assert!(e.one_two.is_none(), "la pared se concreta y se cierra");
        assert!(e.ball.owner.is_none(), "el balón vuelve a viajar");
        assert_eq!(e.ball.last_touch.map(|t| t.player), Some(receiver));
        let to_runner =
            (e.teams[0].players[0].pos - e.teams[0].players[receiver].pos).normalized_or(Vec2::X);
        assert!(
            e.ball.velocity.normalized_or(Vec2::X).dot(to_runner) > 0.5,
            "la devolución va al que se desmarcó: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn one_two_expires_without_a_return() {
        let mut e = engine(8);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(40.0, 34.0));
        place(&mut e, 0, 1, Vec2::new(55.0, 34.0));
        place(&mut e, 1, 0, Vec2::new(100.0, 34.0));
        e.ball.pos = e.teams[0].players[0].pos;
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        assert!(e.one_two_pass(PlayerRef { team: 0, player: 0 }, Vec2::ZERO));
        // Nadie la juega: la pared caduca y el que arrancó deja de correr.
        e.ball.owner = None;
        for _ in 0..200 {
            e.update_one_two(1.0 / 60.0);
        }
        assert!(e.one_two.is_none());
        assert_eq!(e.teams[0].players[0].run_timer, 0.0);
    }

    // ------------------------------------------------------------------
    // Centros y pases
    // ------------------------------------------------------------------

    fn crossing_scene(seed: u64) -> MatchEngine {
        let mut e = engine(seed);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(80.0, 8.0));
        place(&mut e, 0, 1, Vec2::new(96.0, 34.0));
        place(&mut e, 0, 2, Vec2::new(92.0, 24.0));
        place(&mut e, 1, 0, Vec2::new(104.0, 34.0));
        e.teams[1].players[0].position = Position::Gk;
        e.teams[0].players[0].facing = Vec2::X;
        e.ball.pos = e.teams[0].players[0].pos;
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e
    }

    #[test]
    fn cross_varieties_have_distinct_shapes() {
        let owner = PlayerRef { team: 0, player: 0 };

        let mut low = crossing_scene(11);
        low.cross_low(owner);
        assert_eq!(low.stats.low_crosses[0], 1);
        assert!(
            low.ball.vertical_velocity < 1.0,
            "el centro raso va por el piso: {}",
            low.ball.vertical_velocity
        );

        let mut early = crossing_scene(11);
        early.cross_early(owner);
        assert_eq!(early.stats.early_crosses[0], 1);
        assert!(
            early.ball.vertical_velocity > low.ball.vertical_velocity,
            "el anticipado va por arriba: {} vs {}",
            early.ball.vertical_velocity,
            low.ball.vertical_velocity
        );
        assert!(early.ball.velocity.x > 0.0, "llega al área");
        assert!(early.ball.spin.abs() > 0.0, "con comba");
    }

    #[test]
    fn measured_lofted_pass_drops_and_driven_pass_is_flat_and_fast() {
        let owner = PlayerRef { team: 0, player: 0 };
        let target = Vec2::new(96.0, 34.0);

        let mut loft = crossing_scene(12);
        loft.measured_lofted_pass(owner, target, Some(1));

        let mut driven = crossing_scene(12);
        driven.driven_pass(owner, target, Some(1), 1.0);

        assert!(
            loft.ball.vertical_velocity > driven.ball.vertical_velocity + 1.0,
            "el bombeado sube: {} vs {}",
            loft.ball.vertical_velocity,
            driven.ball.vertical_velocity
        );
        assert!(
            driven.ball.velocity.length() > loft.ball.velocity.length(),
            "el conducido es más fuerte: {} vs {}",
            driven.ball.velocity.length(),
            loft.ball.velocity.length()
        );
    }

    #[test]
    fn pass_kinds_change_the_trajectory() {
        let owner = PlayerRef { team: 0, player: 0 };
        let setup = || {
            let mut e = crossing_scene(13);
            e.teams[0].players[0].pos = Vec2::new(50.0, 34.0);
            e.ball.pos = e.teams[0].players[0].pos;
            e
        };
        let mut ground = setup();
        ground.human_pass(owner, Vec2::new(1.0, 0.0), PassKind::Ground, false, 0.0);
        let ground_speed = ground.ball.velocity.length();
        assert_eq!(ground.ball.vertical_velocity, 0.0);

        let mut lofted = setup();
        lofted.human_pass(owner, Vec2::new(1.0, 0.0), PassKind::Lofted, false, 0.0);
        assert!(lofted.ball.vertical_velocity > 1.0);

        let mut driven = setup();
        driven.human_pass(owner, Vec2::new(1.0, 0.0), PassKind::Driven, false, 0.0);
        assert!(driven.ball.velocity.length() > ground_speed);
    }

    // ------------------------------------------------------------------
    // Amague
    // ------------------------------------------------------------------

    #[test]
    fn fake_gesture_freezes_the_gesture_and_allows_a_direction_change() {
        let mut e = engine(13);
        e.set_human_team(Some(0));
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(50.0, 34.0));
        e.teams[0].players[0].facing = Vec2::X;
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = e.teams[0].players[0].pos;
        e.humans[0].as_mut().unwrap().controlled = Some(0);
        let owner = PlayerRef { team: 0, player: 0 };

        e.apply_input(PlayerInput {
            fake: true,
            shoot: true,
            move_dir: Vec2::Y,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert_eq!(e.stats.fake_shots[0], 1);
        assert_eq!(e.stats.shots[0], 0, "el amague no es un remate");
        assert_eq!(e.ball.owner, Some(owner), "no suelta el balón");
        assert!(e.teams[0].players[0].burst_timer > 0.0);
        assert!(e.teams[0].players[0].kick_timer > 0.0);
        assert!(e.teams[0].players[0].target.y > 34.0);

        // El gesto no clava al jugador: puede salir hacia el otro lado.
        e.apply_input(PlayerInput {
            fake: true,
            move_dir: -Vec2::Y,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.teams[0].players[0].target.y < 34.0);
    }

    // ------------------------------------------------------------------
    // Control cerrado y freno en seco
    // ------------------------------------------------------------------

    #[test]
    fn step_on_ball_and_hard_stop_kill_the_momentum() {
        let mut e = engine(17);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(50.0, 34.0));
        e.teams[0].players[0].vel = Vec2::new(8.0, 0.0);
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e.ball.velocity = Vec2::new(10.0, 0.0);
        let owner = PlayerRef { team: 0, player: 0 };

        e.step_on_ball(owner);
        assert!(e.teams[0].players[0].vel.length() < 2.0);
        assert_eq!(e.ball.velocity, Vec2::ZERO);
        assert_eq!(e.teams[0].players[0].target, e.teams[0].players[0].pos);

        // Freno en seco: clava el cuerpo y mira hacia donde pidió.
        e.teams[0].players[0].vel = Vec2::new(8.0, 0.0);
        e.brake_player(0, 0, Vec2::new(-1.0, 0.0));
        assert!(e.teams[0].players[0].vel.length() < 3.0);
        assert!(e.teams[0].players[0].facing.x < 0.0);
        assert_eq!(e.teams[0].players[0].target, e.teams[0].players[0].pos);
    }

    #[test]
    fn closed_control_secures_the_first_touch() {
        let mut e = engine(19);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(50.0, 34.0));
        e.teams[0].players[0].attributes.ball_control = 99;
        e.teams[0].players[0].close_control_timer = 0.6;
        e.ball.pos = Vec2::new(50.5, 34.0);
        e.ball.velocity = Vec2::new(18.0, 0.0);
        e.update_possession();
        assert_eq!(
            e.ball.owner.map(|o| o.player),
            Some(0),
            "control cerrado retiene una pelota rápida"
        );
        assert_eq!(e.teams[0].players[0].close_control_timer, 0.0);
    }

    // ------------------------------------------------------------------
    // Filigranas
    // ------------------------------------------------------------------

    #[test]
    fn right_stick_picks_the_skill_by_direction() {
        let mut e = engine(23);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(50.0, 34.0));
        let owner = PlayerRef { team: 0, player: 0 };
        let reset = |e: &mut MatchEngine| {
            e.ball.owner = Some(owner);
            e.ball.pos = e.teams[0].players[0].pos;
            e.ball.velocity = Vec2::ZERO;
            e.teams[0].players[0].pos = Vec2::new(50.0, 34.0);
            e.teams[0].players[0].facing = Vec2::X;
        };

        reset(&mut e);
        assert_eq!(e.skill_move(owner, Vec2::X), SkillMove::Elastica);
        assert!(e.ball.owner.is_none());
        assert!(e.ball.velocity.x > 5.0);

        reset(&mut e);
        assert_eq!(e.skill_move(owner, Vec2::Y), SkillMove::LateralFeint);

        reset(&mut e);
        assert_eq!(e.skill_move(owner, -Vec2::X), SkillMove::Roulette);

        assert_eq!(e.stats.skill_moves[0], 3);
        // En todas el jugador queda con el impulso de la gambeta.
        assert!(e.teams[0].players[0].burst_timer > 0.0);
    }

    // ------------------------------------------------------------------
    // Supercancelación
    // ------------------------------------------------------------------

    #[test]
    fn super_cancel_aborts_the_slide() {
        let mut e = engine(29);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let ci = e.controlled_index().unwrap();
        e.teams[0].players[ci].slide_timer = 0.5;
        e.teams[0].players[ci].slide_dir = Vec2::X;

        e.apply_input(PlayerInput {
            super_cancel: true,
            move_dir: Vec2::new(0.0, -1.0),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert_eq!(e.teams[0].players[ci].slide_timer, 0.0);
        assert_eq!(e.stats.super_cancels[0], 1);
        assert!(e.teams[0].players[ci].target.y < e.teams[0].players[ci].pos.y);

        // Sin cancelar, la barrida sigue y no se puede cambiar de dirección.
        e.teams[0].players[ci].slide_timer = 0.5;
        e.teams[0].players[ci].slide_dir = Vec2::X;
        e.apply_input(PlayerInput {
            move_dir: Vec2::new(0.0, -1.0),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.teams[0].players[ci].slide_timer > 0.0);
    }

    // ------------------------------------------------------------------
    // Segundo jugador y cambio dirigido
    // ------------------------------------------------------------------

    #[test]
    fn second_press_and_directed_switch_pick_the_right_teammate() {
        let mut e = engine(31);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(50.0, 34.0));
        place(&mut e, 0, 1, Vec2::new(55.0, 40.0));
        place(&mut e, 0, 2, Vec2::new(45.0, 20.0));
        place(&mut e, 1, 0, Vec2::new(60.0, 34.0));
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        e.ball.pos = e.teams[1].players[0].pos;
        e.humans[0].as_mut().unwrap().controlled = Some(0);

        let pressed = e
            .request_second_press(0)
            .expect("hay compañero para presionar");
        assert_eq!(pressed, 1, "el más cercano al portador");
        assert_eq!(e.stats.second_presses[0], 1);
        e.apply_second_press();
        assert!(e.teams[0].players[1].target.distance(e.ball.pos) < 1.0);
        assert!(e.teams[0].players[1].sprint);

        // Cambio dirigido: hacia +Y está el compañero de arriba.
        assert!(e.switch_controlled_towards(0, Vec2::Y));
        assert_eq!(e.controlled_index(), Some(1));
    }

    // ------------------------------------------------------------------
    // Arquero
    // ------------------------------------------------------------------

    fn keeper_setup(seed: u64) -> (MatchEngine, usize) {
        let mut e = engine(seed);
        let gk = e.teams[0].goalkeeper_index().unwrap();
        clear_pitch(&mut e);
        place(&mut e, 0, gk, Vec2::new(5.0, 34.0));
        e.teams[0].players[gk].position = Position::Gk;
        e.teams[0].players[gk].facing = Vec2::X;
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: gk,
        });
        e.ball.pos = e.teams[0].players[gk].pos;
        (e, gk)
    }

    #[test]
    fn keeper_punt_goes_long_and_high() {
        let (mut e, gk) = keeper_setup(37);
        place(&mut e, 0, 1, Vec2::new(45.0, 30.0));
        e.keeper_punt(0, gk, Vec2::ZERO, 0.6);
        assert_eq!(e.stats.keeper_punts[0], 1);
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.vertical_velocity > 5.0,
            "volea alta: {}",
            e.ball.vertical_velocity
        );
        assert!(e.ball.velocity.x > 5.0);
        assert!(e.keeper_release[0] > 0.0);
    }

    #[test]
    fn keeper_hand_distributions_short_through_and_roll() {
        // Saque raso con la mano.
        let (mut e, gk) = keeper_setup(41);
        place(&mut e, 0, 1, Vec2::new(20.0, 34.0));
        e.keeper_throw_short(0, gk, Vec2::ZERO, 0.6);
        assert_eq!(e.stats.keeper_hand_distributions[0], 1);
        assert!(e.ball.owner.is_none());
        assert!(
            e.ball.vertical_velocity < 1.5,
            "saque raso: {}",
            e.ball.vertical_velocity
        );
        assert_eq!(e.ball.last_touch.map(|t| t.player), Some(gk));

        // Saque al hueco del que arranca.
        let (mut e, gk) = keeper_setup(43);
        place(&mut e, 0, 1, Vec2::new(40.0, 34.0));
        e.teams[0].players[1].break_timer = 1.0;
        e.keeper_throw_through(0, gk, Vec2::ZERO, 0.6);
        assert_eq!(e.stats.keeper_hand_distributions[0], 1);
        assert!(e.ball.velocity.x > 5.0);

        // Soltar el balón al piso: sigue en juego pero el arquero no puede
        // volver a tomarlo con las manos hasta que otro lo toque.
        let (mut e, gk) = keeper_setup(47);
        e.keeper_roll(0, gk, Vec2::ZERO, 0.6);
        assert!(e.ball.owner.is_none());
        assert_eq!(e.ball.height, 0.0);
        assert!(e.ball.velocity.length() < 4.0);
        assert!(e.keeper_release[0] > 0.0);
        e.ball.pos = e.teams[0].players[gk].pos + Vec2::new(0.3, 0.0);
        e.ball.velocity = Vec2::ZERO;
        e.update_possession();
        assert_ne!(
            e.ball.owner,
            Some(PlayerRef {
                team: 0,
                player: gk
            }),
            "no puede re-tomarla enseguida"
        );
    }

    #[test]
    fn keeper_rush_leaves_the_goal_but_not_his_half() {
        let (mut e, gk) = keeper_setup(53);
        e.ball.owner = None;
        e.ball.pos = Vec2::new(30.0, 34.0);
        e.keeper_rush(0, gk);
        assert_eq!(e.stats.keeper_rushes[0], 1);
        assert!(e.teams[0].players[gk].target.x > e.teams[0].players[gk].pos.x);
        assert!(e.teams[0].players[gk].sprint);
        assert!(e.teams[0].players[gk].target.x <= geometry::CENTER.x);
    }

    #[test]
    fn human_keeper_action_is_wired_through_input() {
        let (mut e, gk) = keeper_setup(59);
        e.set_human_team(Some(0));
        assert_eq!(e.controlled_index(), Some(gk));
        e.apply_input(PlayerInput {
            keeper_action: Some(KeeperAction::Punt),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert_eq!(e.stats.keeper_punts[0], 1);
    }

    #[test]
    fn keeper_punt_follows_the_human_direction_and_power() {
        let punt = |power: f32| {
            let (mut e, _gk) = keeper_setup(67);
            e.set_human_team(Some(0));
            place(&mut e, 0, 1, Vec2::new(10.0, 62.0));
            place(&mut e, 0, 2, Vec2::new(10.0, 6.0));
            e.apply_input(PlayerInput {
                keeper_action: Some(KeeperAction::Punt),
                move_dir: Vec2::Y,
                shot_power: power,
                ..Default::default()
            });
            e.apply_human(0.0);
            (e.ball.velocity, e.ball.vertical_velocity)
        };
        let (velocity, lift) = punt(0.9);
        assert!(
            velocity.y > 0.0 && velocity.y > velocity.x.abs(),
            "la dirección del stick manda en el saque: {velocity:?}"
        );
        assert!(lift > 5.0, "el saque es elevado: {lift}");
        let (_, weak_lift) = punt(0.2);
        assert!(lift > weak_lift, "más potencia, más altura: {weak_lift} vs {lift}");
    }

    // ------------------------------------------------------------------
    // Apuntado manual
    // ------------------------------------------------------------------

    fn aiming_scene(seed: u64) -> MatchEngine {
        let mut e = engine(seed);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(70.0, 34.0));
        place(&mut e, 0, 1, Vec2::new(85.0, 34.0));
        place(&mut e, 1, 0, Vec2::new(104.0, 34.0));
        e.teams[1].players[0].position = Position::Gk;
        e.teams[0].players[0].facing = Vec2::X;
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = e.teams[0].players[0].pos;
        e
    }

    #[test]
    fn manual_aim_points_the_shot() {
        let owner = PlayerRef { team: 0, player: 0 };
        let mut up = aiming_scene(61);
        up.shoot_manual(owner, 34.0, 0.8, Vec2::Y, ShotKind::Normal);
        let mut down = aiming_scene(61);
        down.shoot_manual(owner, 34.0, 0.8, -Vec2::Y, ShotKind::Normal);
        assert!(
            up.ball.velocity.y > down.ball.velocity.y + 2.0,
            "el stick derecho manda: {} vs {}",
            up.ball.velocity.y,
            down.ball.velocity.y
        );
        assert_eq!(up.stats.shots[0], 1);
    }

    #[test]
    fn manual_aim_overrides_the_automatic_pass_target() {
        let owner = PlayerRef { team: 0, player: 0 };

        let mut auto = aiming_scene(63);
        auto.human_pass(owner, Vec2::ZERO, PassKind::Auto, false, 0.0);
        assert!(
            auto.ball.velocity.x > 5.0,
            "el pase automático busca al compañero de enfrente: {:?}",
            auto.ball.velocity
        );

        let mut manual = aiming_scene(63);
        manual.human_pass(owner, Vec2::Y, PassKind::Auto, true, 0.0);
        assert!(
            manual.ball.velocity.y > manual.ball.velocity.x.abs(),
            "el apuntado manual manda: {:?}",
            manual.ball.velocity
        );
    }

    // ------------------------------------------------------------------
    // Métricas IA vs IA
    // ------------------------------------------------------------------

    #[test]
    fn ai_vs_ai_action_metrics_over_twenty_seeds() {
        let mut one_twos = 0u32;
        let mut fake_shots = 0u32;
        let mut skill_moves = 0u32;
        let mut low_crosses = 0u32;
        let mut early_crosses = 0u32;
        let mut keeper_hands = 0u32;
        let mut keeper_punts = 0u32;
        let mut super_cancels = 0u32;
        let mut second_presses = 0u32;
        for seed in 0..20 {
            let mut e = engine(seed);
            e.simulate_to_end();
            assert!(e.finished(), "semilla {seed} no terminó");
            for team in 0..2 {
                one_twos += e.stats.one_twos[team];
                fake_shots += e.stats.fake_shots[team];
                skill_moves += e.stats.skill_moves[team];
                low_crosses += e.stats.low_crosses[team];
                early_crosses += e.stats.early_crosses[team];
                keeper_hands += e.stats.keeper_hand_distributions[team];
                keeper_punts += e.stats.keeper_punts[team];
                super_cancels += e.stats.super_cancels[team];
                second_presses += e.stats.second_presses[team];
            }
        }
        println!(
            "20 semillas IA vs IA: paredes={one_twos} amagues={fake_shots} filigranas={skill_moves} \
             centros_rasos={low_crosses} centros_anticipados={early_crosses} \
             saques_mano={keeper_hands} voleas={keeper_punts} supercancel={super_cancels} \
             segundo_jugador={second_presses}"
        );
        // Centros y saques del arquero son eventos de contexto raros por
        // partido: se exige un abanico de acciones avanzadas en conjunto en vez
        // de cada categoría por separado (cada una tiene su test de escena
        // determinista). Paredes y filigranas sí deben aparecer siempre.
        let advanced = one_twos
            + fake_shots
            + skill_moves
            + low_crosses
            + early_crosses
            + keeper_hands
            + keeper_punts
            + super_cancels
            + second_presses;
        assert!(
            advanced > 10,
            "la IA debe usar acciones avanzadas: {advanced}"
        );
        assert!(one_twos > 0, "la IA debe usar paredes");
        assert!(skill_moves > 0, "la IA debe usar filigranas");
    }

    #[test]
    fn a_neutral_stick_pass_follows_the_players_facing() {
        // Sin dirección de stick y sin compañeros a la vista, el pase sale hacia
        // donde mira el portador; antes salía recto al frente aunque el cuerpo
        // apuntara al costado.
        let mut e = engine(106);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(60.0, 34.0));
        place(&mut e, 1, 0, Vec2::new(90.0, 34.0));
        e.teams[0].players[0].facing = Vec2::new(0.0, -1.0);
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(60.0, 34.0);
        e.human_pass(
            PlayerRef { team: 0, player: 0 },
            Vec2::ZERO,
            PassKind::Auto,
            false,
            0.0,
        );
        assert!(
            e.ball.velocity.y < -8.0 && e.ball.velocity.x.abs() < 1.0,
            "el pase sigue la orientación del jugador: {:?}",
            e.ball.velocity
        );
        // Lo mismo entrando por la entrada real de la ranura humana (stick
        // neutro + botón de pase), que es el camino del partido.
        let mut e = engine(109);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(60.0, 34.0));
        place(&mut e, 1, 0, Vec2::new(90.0, 34.0));
        e.teams[0].players[0].facing = Vec2::new(0.0, -1.0);
        e.set_human_team(Some(0));
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(60.0, 34.0);
        e.apply_input(PlayerInput {
            pass: true,
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(
            e.ball.velocity.y < -8.0 && e.ball.velocity.x.abs() < 1.0,
            "el pase del humano con stick neutro sigue su orientación: {:?}",
            e.ball.velocity
        );
        // Y con la mira puesta al costado, tampoco se va al frente.
        let mut e = engine(104);
        clear_pitch(&mut e);
        place(&mut e, 0, 0, Vec2::new(60.0, 34.0));
        place(&mut e, 0, 1, Vec2::new(85.0, 34.0)); // adelante
        place(&mut e, 0, 2, Vec2::new(45.0, 34.0)); // atrás
        e.ball.owner = Some(PlayerRef { team: 0, player: 0 });
        e.ball.pos = Vec2::new(60.0, 34.0);
        e.human_pass(
            PlayerRef { team: 0, player: 0 },
            Vec2::new(0.0, -1.0),
            PassKind::Auto,
            false,
            0.0,
        );
        assert!(
            e.ball.velocity.y < -8.0 && e.ball.velocity.x.abs() < 2.0,
            "apuntar al costado manda al costado: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn a_keeper_throw_backwards_follows_the_aim() {
        // Sin nadie atrás, mirar hacia el propio arco lanza la pelota hacia
        // atrás (espacio), no al compañero más cercano que está adelante.
        let (mut e, gk) = keeper_setup(101);
        place(&mut e, 0, 1, Vec2::new(25.0, 34.0));
        place(&mut e, 0, 2, Vec2::new(35.0, 12.0));
        place(&mut e, 0, 3, Vec2::new(35.0, 56.0));
        e.keeper_throw_short(0, gk, Vec2::new(-1.0, 0.0), 0.3);
        assert!(
            e.ball.owner.is_none() && e.ball.velocity.x < -2.0,
            "el saque con la mano va hacia donde apunta el arquero: {:?}",
            e.ball.velocity
        );
        assert!(
            e.pass_flight.is_none(),
            "sin destinatario atrás, sale al espacio"
        );
        // Con un compañero alineado atrás, el saque va a su encuentro.
        let (mut e, gk) = keeper_setup(102);
        place(&mut e, 0, 1, Vec2::new(2.0, 30.0));
        place(&mut e, 0, 2, Vec2::new(35.0, 34.0));
        e.keeper_throw_short(0, gk, Vec2::new(-1.0, 0.0), 0.3);
        let pass = e.pass_flight.expect("hay destinatario alineado atrás");
        assert_eq!(pass.player, 1, "elige al compañero que está atrás");
        assert!(
            e.ball.velocity.x < 0.0,
            "el balón va hacia atrás: {:?}",
            e.ball.velocity
        );
        // Si nadie está en el cono estricto pero hay un compañero a la altura
        // del arquero o detrás, el saque va a él (no se arriesga el arco propio).
        let (mut e, gk) = keeper_setup(111);
        place(&mut e, 0, 1, Vec2::new(4.0, 16.0));
        place(&mut e, 0, 2, Vec2::new(35.0, 34.0));
        e.keeper_throw_short(0, gk, Vec2::new(-1.0, 0.0), 0.3);
        let pass = e.pass_flight.expect("hay compañero atrasado a la altura");
        assert_eq!(pass.player, 1);
        assert!(
            e.ball.velocity.y < 0.0,
            "la pelota va hacia el compañero atrasado: {:?}",
            e.ball.velocity
        );
        // Por la entrada real: arquero humano con las manos, stick hacia atrás
        // y botón de pase (la acción de arquero y el pase común armados juntos).
        let (mut e, gk) = keeper_setup(110);
        e.set_human_team(Some(0));
        place(&mut e, 0, 1, Vec2::new(25.0, 34.0));
        place(&mut e, 0, 2, Vec2::new(35.0, 12.0));
        e.apply_input(PlayerInput {
            keeper_action: Some(KeeperAction::ThrowShort),
            pass: true,
            move_dir: Vec2::new(-1.0, 0.0),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert_eq!(e.stats.keeper_hand_distributions[0], 1);
        assert_ne!(
            e.ball.owner,
            Some(PlayerRef { team: 0, player: gk }),
            "el arquero juega el balón"
        );
        assert!(
            e.ball.velocity.x < -2.0,
            "el saque del arquero humano con stick atrás va hacia atrás: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn a_keeper_punt_backwards_follows_the_aim() {
        let (mut e, gk) = keeper_setup(103);
        place(&mut e, 0, 1, Vec2::new(25.0, 34.0));
        place(&mut e, 0, 2, Vec2::new(35.0, 12.0));
        e.keeper_punt(0, gk, Vec2::new(-1.0, 0.0), 0.3);
        assert!(
            e.ball.velocity.x < 0.0,
            "la volea apuntada atrás no se da vuelta al frente: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn a_keeper_with_the_ball_at_his_feet_passes_with_the_foot() {
        // Cesión al arquero (balón a los pies, sin manos): la tecla de pase
        // manda a la vez la acción de arquero y el pase común; como la acción
        // de manos no vale, se juega el pase con el pie.
        let (mut e, gk) = keeper_setup(107);
        e.set_human_team(Some(0));
        e.keeper_holding_hands[0] = false;
        e.keeper_backpass[0] = true;
        place(&mut e, 0, 1, Vec2::new(25.0, 34.0));
        e.apply_input(PlayerInput {
            keeper_action: Some(KeeperAction::ThrowShort),
            pass: true,
            move_dir: Vec2::new(1.0, 0.0),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert!(e.ball.owner.is_none(), "el balón sale de los pies");
        assert!(
            e.ball.speed() > 5.0,
            "el pase se ejecuta: {}",
            e.ball.speed()
        );
        assert_eq!(e.teams[0].players[gk].touches, 1);
        assert_eq!(
            e.stats.keeper_hand_distributions[0], 0,
            "no usó las manos"
        );
        // Con las manos, en cambio, el saque es la acción de arquero (una sola).
        let (mut e, _gk) = keeper_setup(108);
        e.set_human_team(Some(0));
        place(&mut e, 0, 1, Vec2::new(25.0, 34.0));
        e.apply_input(PlayerInput {
            keeper_action: Some(KeeperAction::ThrowShort),
            pass: true,
            move_dir: Vec2::new(1.0, 0.0),
            ..Default::default()
        });
        e.apply_human(0.0);
        assert_eq!(e.stats.keeper_hand_distributions[0], 1);
        assert!(e.ball.speed() > 3.0, "el saque con la mano se ejecuta");
    }
}
