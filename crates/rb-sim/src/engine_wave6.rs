//! Ajustes de la ola 6 sobre el motor: árbitro tocado por el balón (Ley 9),
//! precisión de pases en las estadísticas, contacto de las barridas, fidelidad
//! del apuntado, saque del medio, achique de ángulo del arquero y contador de
//! retención en pelota parada.
//!
//! Vive en un submódulo de [`crate::engine`] para compartir los campos privados
//! del motor sin abrir la API pública del crate.

use rb_core::math::Vec2;

use crate::ball::PlayerRef;

use super::{MatchEngine, FIXED_DT, SLIDE_REACH};

/// Ventana (s reales) en la que se resuelve un pase: si al terminar nadie del
/// mismo equipo lo tocó, el intento quedó incompleto.
const PASS_ATTEMPT_SECONDS: f32 = 4.0;
/// Distancia a la que el balón se considera en contacto con el árbitro (m):
/// radio del cuerpo del árbitro.
pub(super) const REFEREE_CONTACT_RADIUS: f32 = 0.9;

/// Pase en curso, para medir precisión: quién lo jugó y qué se espera.
#[derive(Debug, Clone, Copy)]
pub(super) struct PendingPass {
    /// Equipo que lo jugó.
    team: usize,
    /// Jugador que lo jugó.
    passer: usize,
    /// Último toque del balón al momento del pase (el del pase mismo).
    last_touch: Option<PlayerRef>,
    /// El pase fue largo (más de [`crate::engine::LONG_PASS_DISTANCE`] m): se
    /// lleva la precisión aparte del pase corto.
    long: bool,
    /// Segundos restantes de la ventana.
    timer: f32,
}

impl MatchEngine {
    // -----------------------------------------------------------------
    // Precisión de pases (MatchStats)
    // -----------------------------------------------------------------

    /// Arranca la medición de un pase: todo pase es un intento y sólo se
    /// completa si el balón llega a un compañero.
    ///
    /// Si había otro pase pendiente del mismo equipo, este pase lo completa
    /// (el compañero lo recibió y lo jugó); si era del rival, el pase anterior
    /// fracasó.
    pub(super) fn begin_pass_attempt(&mut self, owner: PlayerRef, long: bool) {
        if let Some(previous) = self.pending_pass.take() {
            if previous.team == owner.team && previous.passer != owner.player {
                self.complete_pass_attempt(previous);
            }
        }
        self.pass_tries[owner.team][usize::from(long)] += 1;
        self.pending_pass = Some(PendingPass {
            team: owner.team,
            passer: owner.player,
            last_touch: self.ball.last_touch,
            long,
            timer: PASS_ATTEMPT_SECONDS,
        });
    }

    /// Suma un pase completado: al total del partido y al desglose corto/largo.
    fn complete_pass_attempt(&mut self, pass: PendingPass) {
        self.stats.passes_completed[pass.team] += 1;
        self.pass_done[pass.team][usize::from(pass.long)] += 1;
    }

    /// Avanza el pase pendiente: lo completa si un compañero toca el balón y lo
    /// descarta si lo intercepta un rival, sale de juego o vence la ventana.
    pub(super) fn advance_pass_attempt(&mut self, dt: f32) {
        let Some(mut pass) = self.pending_pass else {
            return;
        };
        // El balón salió de la cancha: el pase se pierde por eso, no por el
        // receptor.
        let ball = self.ball.pos;
        if ball.x < 0.0
            || ball.y < 0.0
            || ball.x > self.pitch.length
            || ball.y > self.pitch.width
        {
            self.pass_failures[pass.team][1] += 1;
            self.pending_pass = None;
            return;
        }
        if let Some(owner) = self.ball.owner {
            if owner.team == pass.team && owner.player != pass.passer {
                self.complete_pass_attempt(pass);
            } else if owner.team != pass.team {
                self.pass_failures[pass.team][0] += 1;
            }
            self.pending_pass = None;
            return;
        }
        if let Some(touch) = self.ball.last_touch {
            let is_passer = touch.team == pass.team && touch.player == pass.passer;
            if Some(touch) != pass.last_touch && !is_passer {
                if touch.team == pass.team {
                    self.complete_pass_attempt(pass);
                } else {
                    self.pass_failures[pass.team][0] += 1;
                }
                self.pending_pass = None;
                return;
            }
        }
        pass.timer -= dt;
        if pass.timer > 0.0 {
            self.pending_pass = Some(pass);
        } else {
            self.pass_failures[pass.team][2] += 1;
            self.pending_pass = None;
        }
    }

    /// Cierra el pase pendiente sin completarlo (reinicio, salida del balón).
    pub(super) fn fail_pending_pass(&mut self) {
        if let Some(pass) = self.pending_pass {
            self.pass_failures[pass.team][2] += 1;
        }
        self.pending_pass = None;
    }

    // -----------------------------------------------------------------
    // Árbitro tocado por el balón (Ley 9)
    // -----------------------------------------------------------------

    /// Resuelve el contacto del balón con el árbitro. Devuelve `true` si el
    /// juego se debe detener (balón a tierra); si no, desvía el balón y sigue.
    pub(super) fn handle_referee_ball_touch(&mut self) -> bool {
        if self.referee_touch_stops_play() {
            return true;
        }
        self.deflect_off_referee();
        false
    }

    /// ¿El toque del árbitro obliga a detener el juego? La Ley 9 detiene la
    /// jugada sólo si el balón termina en gol, si el toque corta un ataque
    /// prometedor o si cambia el equipo en posesión; si no, el juego sigue.
    pub(super) fn referee_touch_stops_play(&self) -> bool {
        // 1) El balón va a entrar al arco: el gol posterior no valdría.
        if self.ball_would_enter_goal() {
            return true;
        }
        let Some(last) = self.ball.last_touch else {
            return false;
        };
        let last_team = last.team;
        // 2) Ataque prometedor: el último que tocó tenía el balón en campo
        // rival, con velocidad de ataque hacia el arco contrario.
        let dir = self.teams[last_team].attacking_dir;
        let goal = self.attacking_goal(last_team);
        let toward_goal = (goal - self.ball.pos).dot(self.ball.velocity) > 0.0;
        let in_attacking_third =
            (self.ball.pos.x - self.pitch.center().x) * dir > self.pitch.length / 6.0;
        if toward_goal && in_attacking_third && self.ball.speed() > 8.0 {
            return true;
        }
        // 3) Cambio de posesión: el equipo que tenía el balón lo pierde porque
        // el desvío deja al rival claramente más cerca de la pelota.
        if self.last_owner_team == Some(last_team) {
            let mate = self
                .nearest_player(last_team, self.ball.pos)
                .map(|i| self.teams[last_team].players[i].pos.distance(self.ball.pos));
            let rival = self
                .nearest_player(1 - last_team, self.ball.pos)
                .map(|i| self.teams[1 - last_team].players[i].pos.distance(self.ball.pos));
            if let (Some(mate), Some(rival)) = (mate, rival) {
                if rival + 1.0 < mate {
                    return true;
                }
            }
        }
        false
    }

    /// El balón se desvía contra el árbitro (rebote) y el juego sigue: no se
    /// detiene la jugada por un toque que no cambió nada.
    pub(super) fn deflect_off_referee(&mut self) {
        let away = (self.ball.pos - self.referee).normalized_or(Vec2::X);
        let speed = self.ball.speed();
        let incoming = self.ball.velocity.normalized_or(-away);
        let outgoing = (away * 0.75 + incoming * 0.25).normalized_or(away);
        self.ball.pos = self.pitch.clamp_to_pitch(self.referee + away * REFEREE_CONTACT_RADIUS);
        self.ball.velocity = outgoing * speed * 0.5;
    }

    /// Predice si el balón, con su velocidad actual, terminará dentro de alguno
    /// de los dos arcos (y a altura de gol). Se usa para el toque del árbitro.
    pub(super) fn ball_would_enter_goal(&self) -> bool {
        if self.ball.owner.is_some() {
            return false;
        }
        let physics = self.effective_physics();
        let mut probe = self.ball.clone();
        for _ in 0..150 {
            probe.step(FIXED_DT, &physics);
            if probe.pos.x <= 0.0 {
                return self.pitch.in_goal_mouth(probe.pos.y)
                    && probe.height <= self.pitch.goal_height;
            }
            if probe.pos.x >= self.pitch.length {
                return self.pitch.in_goal_mouth(probe.pos.y)
                    && probe.height <= self.pitch.goal_height;
            }
            if probe.pos.y < 0.0
                || probe.pos.y > self.pitch.width
                || probe.speed() < 1.0
            {
                return false;
            }
        }
        false
    }

    // -----------------------------------------------------------------
    // Barridas: contacto con el balón y precisión
    // -----------------------------------------------------------------

    /// Resuelve el contacto de las barridas en curso contra el balón (con o
    /// sin dueño) en vez de mirar sólo el centro del portador.
    pub(super) fn resolve_slide_contacts(&mut self) {
        // Primero el choque con los cuerpos: una barrida que alcanza a un rival
        // lo toca de verdad y, si lleva el balón, se resuelve como quite.
        self.resolve_slide_body_contacts();
        let mut sliders: Vec<(usize, usize)> = Vec::new();
        for t in 0..2 {
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if p.on_pitch && !p.sent_off && p.slide_timer > 0.0 {
                    sliders.push((t, i));
                }
            }
        }
        if sliders.is_empty() {
            return;
        }
        match self.ball.owner {
            Some(owner) => {
                for (t, i) in sliders {
                    if t == owner.team {
                        continue;
                    }
                    let slider = self.teams[t].players[i].pos;
                    let slide_dir = self.teams[t].players[i].slide_dir.normalized_or_zero();
                    let ball = self.ball.pos;
                    let carrier = self.teams[owner.team].players[owner.player].pos;
                    let in_front =
                        slide_dir.length_sq() < 0.01 || (ball - slider).dot(slide_dir) > -0.3;
                    let ball_contact = slider.distance(ball) <= SLIDE_REACH
                        && self.ball.height < 1.0
                        && in_front;
                    let body_contact = slider.distance(carrier) <= SLIDE_REACH;
                    if ball_contact || body_contact {
                        self.try_tackle_committed(t, i, owner, true);
                    }
                }
            }
            None => {
                for (t, i) in sliders {
                    let slider = self.teams[t].players[i].pos;
                    let slide_dir = self.teams[t].players[i].slide_dir.normalized_or_zero();
                    let ball = self.ball.pos;
                    let in_front =
                        slide_dir.length_sq() < 0.01 || (ball - slider).dot(slide_dir) > -0.3;
                    if slider.distance(ball) <= SLIDE_REACH
                        && self.ball.height < 1.0
                        && in_front
                    {
                        self.slide_play_loose_ball(t, i);
                    }
                }
            }
        }
    }

    /// Una barrida que llega a un balón suelto lo juega: lo controla si viene
    /// lento o lo despeja en la dirección de la barrida si viene fuerte.
    fn slide_play_loose_ball(&mut self, team: usize, index: usize) {
        let dir = self.teams[team].players[index]
            .slide_dir
            .normalized_or(Vec2::X);
        let speed = self.ball.speed();
        let tackling = self.teams[team].players[index].attributes.tackling as f32;
        self.teams[team].players[index].tackle_cooldown = 0.5;
        if speed < 8.0 + tackling * 0.05 {
            self.give_ball_to(team, index);
            self.ball.pos = self.teams[team].players[index].pos + dir * 0.4;
        } else {
            let owner = PlayerRef { team, player: index };
            self.ball.kick(dir * (speed * 0.35).max(2.0), 0.2, owner);
            self.teams[team].players[index].touches += 1;
        }
        self.offside_deliberate_play();
    }

    // -----------------------------------------------------------------
    // Apuntado fiel de pases y disparos
    // -----------------------------------------------------------------

    /// Punto al que apunta un jugador: la dirección elegida se proyecta hasta
    /// la línea del arco rival. Apuntar al palo lleva al palo, apuntar afuera
    /// lleva afuera y apuntar para atrás manda el balón para atrás.
    pub(super) fn aim_point(&self, from: Vec2, aim_dir: Vec2, goal: Vec2) -> Vec2 {
        let aim = aim_dir.normalized_or(Vec2::X);
        let toward = goal.x - from.x;
        if aim.x.abs() > 1e-3 {
            if toward.signum() == aim.x.signum() {
                let t = toward / aim.x;
                if t > 0.0 {
                    let y = from.y + aim.y * t;
                    return self.pitch.clamp_to_pitch(Vec2::new(goal.x, y));
                }
            }
            // Apuntó hacia el otro lado: el balón sale en esa dirección.
            return self.pitch.clamp_to_pitch(from + aim * 14.0);
        }
        // Apuntado lateral puro: se desplaza sobre la boca del arco.
        let (min_y, max_y) = self.pitch.goal_mouth_y();
        Vec2::new(
            goal.x,
            (goal.y + aim.y * (self.pitch.goal_width / 2.0 - 0.25)).clamp(min_y - 3.0, max_y + 3.0),
        )
    }

    // -----------------------------------------------------------------
    // Arquero: achique de ángulo en el 1v1
    // -----------------------------------------------------------------

    /// Punto de achique para un 1v1: sobre la línea balón-arco y a una
    /// distancia del portador que reduce el ángulo de tiro sin quedar pegado a
    /// él (no se lo encara de frente ni se lo deja pasar).
    pub(super) fn one_on_one_spot(&self, team: usize, keeper: usize, carrier: Vec2) -> Vec2 {
        let goal = self.pitch.goal_center(self.defending_goal_side(team));
        let d_goal = carrier.distance(goal);
        let d_keeper = self.teams[team].players[keeper].pos.distance(carrier);
        // Cuanto más cerca está el portador del arco, menos metros hay para
        // salir: el achique se adapta y nunca se pasa de largo.
        let rush = (d_goal * 0.32)
            .clamp(1.2, 4.5)
            .min(d_keeper.max(0.8))
            .min(d_goal - 0.6);
        let mut spot = carrier
            + (goal - carrier).normalized_or(Vec2::new(-self.teams[team].attacking_dir, 0.0))
                * rush.max(0.6);
        // El arquero no sale del área: sin manos fuera sería peor que el 1v1.
        let side = self.defending_goal_side(team);
        for _ in 0..6 {
            if self.pitch.in_penalty_area(spot, side) {
                break;
            }
            spot = goal.lerp(spot, 0.8);
        }
        self.pitch.clamp_to_pitch(spot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry;
    use crate::engine::{MatchConfig, MatchPhase, RestartKind};
    use crate::events::MatchEventKind;
    use crate::input::{PassKind, ShotKind};
    use rb_data::{CompetitionRules, World};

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
        let mut engine = MatchEngine::new(&world, config);
        engine.set_time_scale(120.0);
        engine
    }

    fn outfield(e: &MatchEngine, team: usize) -> usize {
        e.teams[team]
            .on_pitch_indices()
            .into_iter()
            .find(|i| !e.teams[team].players[*i].is_goalkeeper())
            .unwrap()
    }

    // -- Arquero: achique de ángulo en el 1v1 ---------------------------

    #[test]
    fn a_one_on_one_keeper_narrows_the_angle_instead_of_rushing_into_the_carrier() {
        let mut e = engine(1);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        let attacker = outfield(&e, 1);
        let carrier = Vec2::new(16.0, 34.0);
        e.teams[1].players[attacker].pos = carrier;
        e.ball.pos = carrier + Vec2::new(0.3, 0.0);
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: attacker,
        });
        e.teams[0].players[gk].pos = Vec2::new(2.0, 34.0);
        // Nadie más del equipo defensor cerca: es un 1v1.
        for (i, p) in e.teams[0].players.iter_mut().enumerate() {
            if i != gk {
                p.pos = Vec2::new(70.0, 8.0);
            }
        }
        let target = e.keeper_target(0, gk);
        let goal = geometry::goal_center(geometry::GoalSide::Left);
        // Sale de la línea para achicar...
        assert!(
            target.x > e.teams[0].players[gk].pos.x + 0.5,
            "el arquero debe salir a achicar: {target:?}"
        );
        // ...pero no se pega al portador (no va al bulto).
        assert!(
            target.distance(carrier) >= 1.0,
            "no debe quedar encima del rival: {target:?} vs {carrier:?}"
        );
        // Y se para sobre la línea balón-arco.
        let line = geometry::point_segment_distance(target, carrier, goal);
        assert!(line < 1.0, "debe cubrir la línea balón-arco: {line}");
        // Dentro del área: con las manos afuera sería peor.
        assert!(geometry::in_penalty_area(
            target,
            geometry::GoalSide::Left
        ));
    }

    #[test]
    fn a_one_on_one_keeper_does_not_abandon_the_goal_when_a_defender_is_closer() {
        let mut e = engine(2);
        e.phase = MatchPhase::Playing;
        let gk = e.teams[0].goalkeeper_index().unwrap();
        let attacker = outfield(&e, 1);
        let carrier = Vec2::new(16.0, 34.0);
        e.teams[1].players[attacker].pos = carrier;
        e.ball.pos = carrier + Vec2::new(0.3, 0.0);
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: attacker,
        });
        e.teams[0].players[gk].pos = Vec2::new(2.0, 34.0);
        // Un defensor ya está encima del portador: no es un 1v1.
        let defender = outfield(&e, 0);
        e.teams[0].players[defender].pos = carrier - Vec2::new(0.8, 0.0);
        let target = e.keeper_target(0, gk);
        assert!(
            target.distance(carrier) > 2.0,
            "con cobertura no sale al bulto: {target:?}"
        );
        assert!(
            target.x < e.teams[0].players[defender].pos.x,
            "el arquero cubre el arco, no se adelanta al defensor: {target:?}"
        );
    }

    // -- Retención de 8 s: sólo con el balón en las manos ---------------

    #[test]
    fn the_eight_second_count_does_not_run_in_a_goal_kick_decision_window() {
        let mut e = engine(3);
        e.set_human_team(Some(0));
        e.begin_restart(RestartKind::GoalKick, 0, Vec2::new(4.0, 34.0));
        e.execute_restart();
        assert_eq!(e.set_piece_kind(), Some(RestartKind::GoalKick));
        let gk = e.teams[0].goalkeeper_index().unwrap();
        assert!(
            !e.keeper_holding_hands[0],
            "en el saque de arco el balón está en el piso, no en las manos"
        );
        assert_eq!(e.keeper_hold[0], 0.0);
        // La ventana de decisión dura hasta 7 s: se espera más de 8 s y no hay
        // sanción por retención.
        for _ in 0..520 {
            e.step(1.0 / 60.0);
        }
        assert_eq!(
            e.stats.corners[1], 0,
            "elegir el saque no puede costar un córner por los 8 s"
        );
        assert_eq!(e.keeper_hold[0], 0.0);
        assert!(e.teams[0].players[gk].on_pitch);
    }

    // -- Árbitro tocado por el balón (Ley 9) -----------------------------

    /// Deja el balón a punto de tocar al árbitro en el círculo central, con
    /// todos los jugadores lejos para que cada test coloque sólo los que pesan.
    fn referee_touch_scene(e: &mut MatchEngine) {
        e.phase = MatchPhase::Playing;
        e.referee = Vec2::new(50.0, 34.0);
        e.ball.pos = Vec2::new(50.0, 33.6);
        e.ball.velocity = Vec2::new(0.0, 20.0);
        e.ball.owner = None;
        e.ball.last_touch = Some(PlayerRef { team: 0, player: 0 });
        e.last_owner_team = Some(0);
        for t in 0..2 {
            let base_x = if t == 0 { 90.0 } else { 20.0 };
            for (i, p) in e.teams[t].players.iter_mut().enumerate() {
                p.pos = Vec2::new(base_x, 6.0 + i as f32);
            }
        }
    }

    #[test]
    fn a_referee_touch_without_consequences_keeps_the_play_alive() {
        let mut e = engine(4);
        referee_touch_scene(&mut e);
        // El compañero está más cerca que cualquier rival: no cambia la posesión.
        e.teams[0].players[0].pos = Vec2::new(44.0, 34.0);
        e.teams[1].players[1].pos = Vec2::new(80.0, 34.0);
        let speed_before = e.ball.speed();
        let before = e.events().len();
        assert!(!e.handle_referee_ball_touch(), "el juego sigue");
        assert!(
            !e.events()[before..]
                .iter()
                .any(|ev| matches!(ev.kind, MatchEventKind::DroppedBall { .. })),
            "sin gol, ataque prometedor ni cambio de posesión no hay balón a tierra"
        );
        // El balón rebotó contra el árbitro en vez de atravesarlo.
        assert!(e.ball.speed() < speed_before);
        assert!(
            e.ball.pos.distance(e.referee) >= REFEREE_CONTACT_RADIUS - 0.01,
            "el balón no queda dentro del árbitro"
        );
    }

    #[test]
    fn a_referee_touch_that_changes_possession_is_a_dropped_ball() {
        let mut e = engine(5);
        referee_touch_scene(&mut e);
        // El rival quedó encima del balón y el compañero lejos: cambia la posesión.
        e.teams[0].players[0].pos = Vec2::new(90.0, 34.0);
        e.teams[1].players[1].pos = Vec2::new(50.0, 35.0);
        let contact = e.ball.pos;
        assert!(e.handle_referee_ball_touch(), "se detiene la jugada");
        e.drop_ball(contact);
        let home = e.team_id(0);
        assert!(
            e.events().iter().any(|ev| matches!(
                &ev.kind,
                MatchEventKind::DroppedBall { team } if *team == home
            )),
            "el balón a tierra es para el último equipo que tocó"
        );
        assert!(
            e.ball.pos.distance(contact) < 6.0,
            "se reanuda en el punto de contacto: {:?}",
            e.ball.pos
        );
    }

    // -- Barridas: contacto y precisión ----------------------------------

    #[test]
    fn a_slide_reaches_a_loose_ball_in_front_of_it() {
        let mut e = engine(6);
        e.phase = MatchPhase::Playing;
        let slider = outfield(&e, 0);
        e.teams[0].players[slider].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[slider].slide_timer = 0.5;
        e.teams[0].players[slider].slide_dir = Vec2::X;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(51.2, 34.05);
        e.ball.velocity = Vec2::ZERO;
        e.resolve_slide_contacts();
        assert_eq!(
            e.ball.owner,
            Some(PlayerRef {
                team: 0,
                player: slider
            }),
            "la barrida que llega al balón suelto lo juega"
        );
    }

    #[test]
    fn a_slide_does_not_reach_a_ball_behind_it() {
        let mut e = engine(7);
        e.phase = MatchPhase::Playing;
        let slider = outfield(&e, 0);
        e.teams[0].players[slider].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[slider].slide_timer = 0.5;
        e.teams[0].players[slider].slide_dir = Vec2::X;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(48.8, 34.0);
        e.ball.velocity = Vec2::ZERO;
        e.resolve_slide_contacts();
        assert!(e.ball.owner.is_none(), "la barrida no vuelve para atrás");
    }

    #[test]
    fn a_slide_aimed_at_the_ball_challenges_the_carrier_from_ball_distance() {
        let mut e = engine(8);
        e.phase = MatchPhase::Playing;
        let slider = outfield(&e, 0);
        let carrier = outfield(&e, 1);
        e.teams[0].players[slider].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[slider].slide_timer = 0.5;
        e.teams[0].players[slider].slide_dir = Vec2::X;
        // El portador está fuera del alcance por su centro, pero el balón (a sus
        // pies) sí queda al alcance de la barrida.
        e.teams[1].players[carrier].pos = Vec2::new(53.0, 34.0);
        e.ball.owner = Some(PlayerRef {
            team: 1,
            player: carrier,
        });
        e.ball.pos = Vec2::new(52.0, 34.0);
        e.ball.velocity = Vec2::ZERO;
        e.resolve_slide_contacts();
        assert_eq!(e.stats.duels[0], 1, "la barrida disputa el balón");
    }

    // -- Apuntado fiel ----------------------------------------------------

    #[test]
    fn a_manual_shot_follows_the_aimed_direction() {
        let mut e = engine(9);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let shooter = outfield(&e, 0);
        e.teams[0].players[shooter].pos = Vec2::new(80.0, 34.0);
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: shooter,
        });
        e.ball.pos = e.teams[0].players[shooter].pos;
        let owner = PlayerRef {
            team: 0,
            player: shooter,
        };
        e.shoot_manual(owner, 25.0, 0.8, Vec2::new(1.0, 0.6), ShotKind::Normal);
        let dir = e.ball.velocity.normalized_or(Vec2::X);
        assert!(
            dir.y > 0.3,
            "apuntar arriba debe elevar la dirección del remate: {dir:?}"
        );
        // Apuntar para atrás manda el balón para atrás (no al arco).
        e.ball.owner = Some(owner);
        e.ball.pos = e.teams[0].players[shooter].pos;
        e.shoot_manual(owner, 25.0, 0.8, Vec2::new(-1.0, 0.0), ShotKind::Normal);
        assert!(
            e.ball.velocity.x < 0.0,
            "rematar hacia atrás no puede terminar en el arco rival: {:?}",
            e.ball.velocity
        );
    }

    #[test]
    fn an_aimed_pass_never_switches_to_a_teammate_behind() {
        let mut e = engine(10);
        e.set_human_team(Some(0));
        e.phase = MatchPhase::Playing;
        let passer = outfield(&e, 0);
        e.teams[0].players[passer].pos = Vec2::new(50.0, 34.0);
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: passer,
        });
        e.ball.pos = e.teams[0].players[passer].pos;
        // Todos los compañeros atrás: apuntar adelante no puede pasársela a ellos.
        for (i, p) in e.teams[0].players.iter_mut().enumerate() {
            if i != passer {
                p.pos = Vec2::new(20.0, 34.0);
            }
        }
        e.human_pass(
            PlayerRef {
                team: 0,
                player: passer,
            },
            Vec2::new(1.0, 0.0),
            PassKind::Auto,
            false,
            0.0,
        );
        assert!(e.ball.owner.is_none(), "el balón sale al espacio apuntado");
        assert!(
            e.ball.velocity.x > 0.0,
            "la dirección apuntada manda: {:?}",
            e.ball.velocity
        );
    }

    // -- Saque del medio ---------------------------------------------------

    #[test]
    fn kickoff_starts_with_the_taker_at_the_centre_spot() {
        let mut e = engine(11);
        e.begin_restart(RestartKind::Kickoff, 0, geometry::CENTER);
        e.execute_restart();
        // Ley 8: el saque inicial es un golpeo: el que saca patea un pase y no
        // se lleva la pelota.
        assert!(
            e.ball.owner.is_none(),
            "el que saca no conduce: {:?}",
            e.ball.owner
        );
        let taker = e.ball.last_touch.expect("el saque del medio tiene ejecutor");
        assert_eq!(taker.team, 0);
        assert!(
            e.teams[0].players[taker.player]
                .pos
                .distance(geometry::CENTER)
                < 1.0,
            "el que saca debe estar en el círculo: {:?}",
            e.teams[0].players[taker.player].pos
        );
        assert_eq!(e.ball.pos, geometry::CENTER, "el balón sale del medio");
        assert!(
            e.pass_flight.map(|pass| pass.team) == Some(0),
            "el saque se juega como un pase a un compañero"
        );
        // El rival no puede estar dentro del círculo.
        assert!(e.teams[1]
            .players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off)
            .all(|p| p.pos.distance(geometry::CENTER) >= geometry::CENTER_CIRCLE_RADIUS - 0.3));
    }

    // -- Precisión de pases ------------------------------------------------

    #[test]
    fn pass_accuracy_counts_attempts_and_only_teammate_receptions() {
        let mut e = engine(12);
        e.phase = MatchPhase::Playing;
        let passer = outfield(&e, 0);
        let mate = e.teams[0]
            .on_pitch_indices()
            .into_iter()
            .find(|i| *i != passer)
            .unwrap();
        e.teams[0].players[passer].pos = Vec2::new(50.0, 34.0);
        e.teams[0].players[mate].pos = Vec2::new(60.0, 34.0);
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: passer,
        });
        e.ball.pos = e.teams[0].players[passer].pos;

        // Pase 1: llega a un compañero.
        e.pass_to(
            PlayerRef {
                team: 0,
                player: passer,
            },
            e.teams[0].players[mate].pos,
            Some(mate),
            true,
        );
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: mate,
        });
        e.advance_pass_attempt(0.01);
        // Pase 2: lo intercepta un rival.
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: passer,
        });
        e.pass_to(
            PlayerRef {
                team: 0,
                player: passer,
            },
            e.teams[0].players[mate].pos,
            Some(mate),
            true,
        );
        e.ball.owner = Some(PlayerRef { team: 1, player: 0 });
        e.advance_pass_attempt(0.01);

        assert_eq!(e.stats.passes[0], 2);
        assert_eq!(e.stats.passes_completed[0], 1);
        assert!((e.stats.pass_accuracy()[0] - 50.0).abs() < 0.01);
        // Un pase que nadie recibe vence la ventana y queda incompleto.
        e.ball.owner = Some(PlayerRef {
            team: 0,
            player: passer,
        });
        e.pass_to(
            PlayerRef {
                team: 0,
                player: passer,
            },
            Vec2::new(70.0, 40.0),
            None,
            true,
        );
        e.ball.owner = None;
        e.advance_pass_attempt(PASS_ATTEMPT_SECONDS + 0.1);
        assert_eq!(e.stats.passes[0], 3);
        assert_eq!(e.stats.passes_completed[0], 1);
    }

    // -- Sustituciones: un cambio, un cupo --------------------------------

    #[test]
    fn each_substitution_consumes_exactly_one_of_the_three_changes() {
        let mut e = engine(13);
        let limit = e.teams[0].max_subs;
        assert_eq!(e.remaining_substitutions(0), limit);
        for expected_remaining in (0..limit).rev() {
            let out = outfield(&e, 0);
            let incoming = *e.teams[0]
                .bench_indices()
                .iter()
                .find(|i| !e.teams[0].players[**i].is_goalkeeper())
                .unwrap();
            let out_id = e.teams[0].players[out].player_id;
            let in_id = e.teams[0].players[incoming].player_id;
            e.substitute(0, out_id, in_id).unwrap();
            assert_eq!(
                e.remaining_substitutions(0),
                expected_remaining,
                "un cambio consume un solo cupo"
            );
            assert_eq!(e.teams[0].subs_used, limit - expected_remaining);
        }
        // Un cambio más se rechaza.
        let out = outfield(&e, 0);
        let incoming = e.teams[0].bench_indices()[0];
        assert!(e
            .substitute(
                0,
                e.teams[0].players[out].player_id,
                e.teams[0].players[incoming].player_id
            )
            .is_err());
        assert_eq!(e.teams[0].subs_used, limit);
    }

    #[test]
    fn a_player_who_left_cannot_come_back_in_and_does_not_burn_a_change() {
        let mut e = engine(14);
        let out = outfield(&e, 0);
        let incoming = *e.teams[0]
            .bench_indices()
            .iter()
            .find(|i| !e.teams[0].players[**i].is_goalkeeper())
            .unwrap();
        let out_id = e.teams[0].players[out].player_id;
        let in_id = e.teams[0].players[incoming].player_id;
        e.substitute(0, out_id, in_id).unwrap();
        // El que salió ya no está disponible en el banco (Ley 3).
        assert!(!e.teams[0].bench_indices().contains(&out));
        // Ni siquiera se puede intentar: la operación se rechaza y no descuenta
        // otro cambio.
        let other = outfield(&e, 0);
        assert!(e
            .substitute(0, e.teams[0].players[other].player_id, out_id)
            .is_err());
        assert_eq!(e.teams[0].subs_used, 1);
        assert_eq!(e.remaining_substitutions(0), e.teams[0].max_subs - 1);
    }

    /// Un suplente de campo del banco.
    fn bench_outfield(e: &MatchEngine, team: usize) -> usize {
        *e.teams[team]
            .bench_indices()
            .iter()
            .find(|i| !e.teams[team].players[**i].is_goalkeeper())
            .expect("hay suplentes de campo")
    }

    #[test]
    fn standard_rules_give_five_changes_and_one_leaves_four() {
        let mut e = engine(15);
        assert_eq!(e.teams[0].max_subs, 5, "reglas estándar: 5 cambios");
        assert_eq!(e.teams[0].bench_size, 12, "banco de 12");
        assert_eq!(e.remaining_substitutions(0), 5);
        let out = outfield(&e, 0);
        let incoming = bench_outfield(&e, 0);
        e.substitute(
            0,
            e.teams[0].players[out].player_id,
            e.teams[0].players[incoming].player_id,
        )
        .unwrap();
        // Un cambio consume UN cupo, no la ventana entera.
        assert_eq!(e.teams[0].subs_used, 1);
        assert_eq!(e.remaining_substitutions(0), 4);
    }

    #[test]
    fn five_changes_are_accepted_and_the_sixth_is_rejected() {
        let mut e = engine(16);
        for expected_remaining in (0..5).rev() {
            let out = outfield(&e, 0);
            let incoming = bench_outfield(&e, 0);
            e.substitute(
                0,
                e.teams[0].players[out].player_id,
                e.teams[0].players[incoming].player_id,
            )
            .unwrap();
            assert_eq!(e.remaining_substitutions(0), expected_remaining);
        }
        let out = outfield(&e, 0);
        let incoming = bench_outfield(&e, 0);
        let error = e
            .substitute(
                0,
                e.teams[0].players[out].player_id,
                e.teams[0].players[incoming].player_id,
            )
            .unwrap_err();
        assert!(error.contains("no quedan sustituciones"), "{error}");
        assert_eq!(e.teams[0].subs_used, 5);
    }

    #[test]
    fn a_keeper_comes_in_only_for_the_keeper() {
        let mut e = engine(17);
        let keeper = e.teams[0].goalkeeper_index().unwrap();
        let bench_keeper = e.teams[0]
            .bench_indices()
            .into_iter()
            .find(|i| e.teams[0].players[*i].is_goalkeeper())
            .expect("el banco tiene un arquero");
        e.substitute(
            0,
            e.teams[0].players[keeper].player_id,
            e.teams[0].players[bench_keeper].player_id,
        )
        .unwrap();
        assert_eq!(e.teams[0].goalkeepers_on_pitch(), 1);
        assert_eq!(e.teams[0].subs_used, 1);
        // Otro arquero del banco no entra por un jugador de campo.
        let Some(other_keeper) = e.teams[0]
            .bench_indices()
            .into_iter()
            .find(|i| e.teams[0].players[*i].is_goalkeeper())
        else {
            return;
        };
        let field_out = outfield(&e, 0);
        assert!(e
            .substitute(
                0,
                e.teams[0].players[field_out].player_id,
                e.teams[0].players[other_keeper].player_id,
            )
            .is_err());
        assert_eq!(e.teams[0].subs_used, 1, "el rechazo no consume un cambio");
    }

    #[test]
    fn a_change_requested_with_the_ball_in_play_waits_for_the_next_stoppage() {
        let mut e = engine(18);
        e.phase = MatchPhase::Playing;
        let out = outfield(&e, 0);
        let incoming = bench_outfield(&e, 0);
        let out_id = e.teams[0].players[out].player_id;
        let in_id = e.teams[0].players[incoming].player_id;
        // La decisión se puede tomar con el balón en juego: queda pedida.
        e.substitute(0, out_id, in_id).unwrap();
        assert_eq!(e.teams[0].subs_used, 0, "no se cambia en plena jugada");
        assert!(e.teams[0].players[out].on_pitch, "el saliente sigue en cancha");
        assert_eq!(e.pending_substitutions(0), vec![(out_id, in_id)]);
        // El cambio rápido sigue siendo sólo para el juego detenido.
        assert!(e.quick_substitution(0).is_none());
        // Un pedido duplicado se rechaza sin gastar cupo.
        assert!(e.substitute(0, out_id, in_id).is_err());
        assert_eq!(e.pending_substitutions(0).len(), 1);
        // En la próxima interrupción (un lateral para el rival) se ejecuta.
        e.begin_restart(RestartKind::ThrowIn, 1, Vec2::new(52.0, 0.0));
        assert_eq!(e.teams[0].subs_used, 1);
        assert!(!e.teams[0].players[out].on_pitch, "salió en la interrupción");
        assert!(e.teams[0].players[incoming].on_pitch, "entró en la interrupción");
        assert!(e.pending_substitutions(0).is_empty());
        // El cambio se anuncia como evento en el momento en que se hace.
        assert!(e.events().iter().any(|event| matches!(
            &event.kind,
            MatchEventKind::Substitution { out, in_player, .. } if *out == out_id && *in_player == in_id
        )));
    }

    #[test]
    fn a_change_at_a_stoppage_is_accepted() {
        let mut e = engine(19);
        e.phase = MatchPhase::Restart {
            kind: RestartKind::ThrowIn,
            team: 0,
        };
        assert!(e.substitutions_allowed());
        let out = outfield(&e, 0);
        let incoming = bench_outfield(&e, 0);
        e.substitute(
            0,
            e.teams[0].players[out].player_id,
            e.teams[0].players[incoming].player_id,
        )
        .unwrap();
        assert_eq!(e.teams[0].subs_used, 1);
        // El entretiempo también es una interrupción.
        e.phase = MatchPhase::HalfTime;
        assert!(e.substitutions_allowed());
        // Y la pausa previa al alargue.
        e.phase = MatchPhase::ExtraTimeBreak;
        assert!(e.substitutions_allowed());
    }

    #[test]
    fn the_ai_never_rotates_the_human_team() {
        let mut e = engine(5);
        assert!(e.set_human_team_slot(0, Some(0)));
        let team_id = e.teams[0].team_id;
        let mut seen = 0usize;
        let mut forced = 0usize;
        while !e.finished() {
            let hurt_before: Vec<_> = e.teams[0]
                .players
                .iter()
                .filter(|p| p.on_pitch && !p.sent_off && p.must_leave())
                .map(|p| p.player_id)
                .collect();
            e.step(FIXED_DT);
            for event in &e.events[seen..] {
                let MatchEventKind::Substitution { team, out, .. } = &event.kind else {
                    continue;
                };
                if *team != team_id {
                    continue;
                }
                let was_forced = hurt_before.contains(out)
                    || e.teams[0]
                        .players
                        .iter()
                        .find(|p| p.player_id == *out)
                        .map(|p| p.must_leave())
                        .unwrap_or(false);
                assert!(
                    was_forced,
                    "cambio automático no pedido del equipo humano: {event:?}"
                );
                forced += 1;
            }
            seen = e.events.len();
        }
        assert_eq!(usize::from(e.teams[0].subs_used), forced);
    }

    #[test]
    fn the_ai_still_rotates_a_team_without_humans() {
        let mut e = engine(5);
        e.simulate_to_end();
        assert!(e.teams[0].subs_used > 0, "la IA rival sigue rotando");
    }

    #[test]
    fn attach_ai_coach_refuses_the_human_team() {
        let mut e = engine(21);
        assert!(e.set_human_team_slot(0, Some(0)));
        assert!(!e.attach_ai_coach(0), "el equipo humano no recibe IA");
        assert!(!e.has_ai_coach(0));
        assert!(e.attach_ai_coach(1));
        assert!(e.has_ai_coach(1));
    }
}
