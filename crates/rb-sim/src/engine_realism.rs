//! Realismo del motor: recepción de pases, arqueros e inteligencia sin balón.
//!
//! Vive en un submódulo de [`crate::engine`] para poder usar sus campos
//! privados: el motor sigue siendo el dueño del estado y este módulo aporta las
//! decisiones que acercan la simulación al fútbol real.

use rb_core::math::Vec2;

use crate::geometry::GoalSide;

use super::MatchEngine;

/// Duración de la estirada del arquero (s): animación y empuje lateral.
pub(super) const KEEPER_DIVE_SECONDS: f32 = 0.42;
/// Vida máxima de un pase en vuelo que el receptor sigue (s).
const PASS_FLIGHT_SECONDS: f32 = 3.0;
/// Radio (m) desde su arco en el que el arquero puede reclamar un centro de
/// córner sin abandonar el área chica: más lejos, el arco queda vacío.
const CORNER_CLAIM_RADIUS: f32 = 5.5;
/// Radio (m) desde el arquero en el que sale a buscar un balón suelto aunque
/// esté fuera del área: más lejos el arco queda demasiado expuesto.
const LOOSE_BALL_RADIUS: f32 = 18.0;
/// Margen (m) por fuera del borde del área penal en el que aún se anima a
/// salir a buscar un balón suelto.
const LOOSE_BALL_BOX_MARGIN: f32 = 4.0;
/// Ventaja mínima de llegada (s) sobre el rival más rápido para salir a
/// buscar un balón suelto.
const LOOSE_BALL_HEAD_START: f32 = 0.20;

/// Pase en vuelo: quién lo recibió como destinatario y hasta cuándo la jugada
/// se sigue. El receptor no se desentiende: ajusta su trayectoria al balón.
#[derive(Debug, Clone, Copy)]
pub(super) struct PassFlight {
    pub team: usize,
    pub player: usize,
    /// Quién dio el pase. Mientras el pase siga en vuelo y nadie más haya
    /// tocado el balón, el pasador no puede retomarlo: si no, el pase muere a
    /// sus pies a los pocos metros.
    pub passer: Option<crate::ball::PlayerRef>,
    /// Punto al que se jugó el pase.
    pub target: Vec2,
    /// Segundos restantes de la jugada.
    pub timer: f32,
}

impl MatchEngine {
    // -----------------------------------------------------------------
    // Recepción de pases
    // -----------------------------------------------------------------

    /// Punto al que debe ir el receptor de un pase en vuelo.
    ///
    /// En vez de quedarse en su puesto (o correr hacia adelante), va al
    /// encuentro del balón: intercepta su trayectoria con la velocidad que
    /// tiene. Si el balón viene por el aire, espera el punto de caída.
    pub(super) fn receiver_target(&self, team: usize, index: usize) -> Option<Vec2> {
        let pass = self.pass_flight?;
        if pass.team != team || pass.player != index {
            return None;
        }
        if self.ball.owner.is_some() {
            return None;
        }
        let p = &self.teams[team].players[index];
        if p.is_goalkeeper() {
            return None;
        }
        let ball = self.ball.pos;
        // A un toque del balón, va derecho a él.
        if p.pos.distance(ball) < 2.0 {
            return Some(self.pitch.clamp_to_pitch(ball));
        }
        let meeting = if self.ball.is_airborne() {
            // Un balón aéreo se espera donde cae, no donde está.
            self.ball_landing_point()
        } else {
            self.intercept_point(p.pos, p.effective_speed().max(1.0))
        };
        // Se combina con el destino del pase: si la interceptación diverge
        // (un pase al espacio que el balón todavía no alcanzó), el destino
        // manda; si el balón ya va hacia el jugador, manda el encuentro.
        let toward = (ball - p.pos).dot(self.ball.velocity) > 0.0;
        let target = if toward {
            meeting
        } else {
            meeting.lerp(pass.target, 0.35)
        };
        let mut target = self.pitch.clamp_to_pitch(target);
        // Si el punto de encuentro está marcado, se recibe al lado libre: el
        // receptor se despega del marcador en vez de esperar el choque.
        let mark = self.nearest_opponent_distance(team, target);
        if mark < 2.5 {
            if let Some(marker) = self.nearest_opponent(team, target) {
                let away = (target - marker.pos)
                    .normalized_or(Vec2::new(-self.teams[team].attacking_dir, 0.0));
                target = self.pitch.clamp_to_pitch(target + away * (2.5 - mark).min(2.0));
            }
        }
        // Si el pase lo dejó adelantado, no se condena solo: persigue hasta la
        // línea y se contiene. Un pase al espacio que lo habilitó no figura en
        // la foto del offside y sí se sigue hasta el balón.
        let flagged = self
            .offside_pending
            .as_ref()
            .map(|pending| pending.team == team && pending.players.contains(&index))
            .unwrap_or(false);
        if flagged {
            let dir = self.teams[team].attacking_dir;
            let line = self.offside_line(team);
            if (target.x - line) * dir > 0.0 {
                target.x = line - dir * 0.6;
            }
        }
        Some(target)
    }

    /// Registra el pase en vuelo. Lo llama el motor al patear un pase con
    /// destinatario elegido.
    pub(super) fn track_pass_flight(&mut self, team: usize, receiver: usize, target: Vec2) {
        self.pass_flight = Some(PassFlight {
            team,
            player: receiver,
            // El toque del pase ya quedó registrado en `ball.last_touch` al
            // patear (`kick_ball_with_intent`), así que es el pasador real.
            passer: self.ball.last_touch,
            target: self.pitch.clamp_to_pitch(target),
            timer: PASS_FLIGHT_SECONDS,
        });
    }

    /// Envejece el pase en vuelo: si nadie lo recibe, la jugada se rinde.
    pub(super) fn tick_pass_flight(&mut self, dt: f32) {
        let Some(mut pass) = self.pass_flight else {
            return;
        };
        pass.timer -= dt;
        self.pass_flight = if pass.timer > 0.0 { Some(pass) } else { None };
    }

    /// Primer toque orientado: al controlar el balón el cuerpo se abre al
    /// espacio libre y al arco rival, no queda mirando hacia donde vino.
    /// También registra la métrica de recepción.
    pub(super) fn on_ball_received(
        &mut self,
        team: usize,
        index: usize,
        from_pass: bool,
        touch: crate::spatial::FirstTouchOutcome,
        signed_error: f32,
    ) {
        let pos = self.teams[team].players[index].pos;
        let vel = self.teams[team].players[index].vel;
        let is_keeper = self.teams[team].players[index].is_goalkeeper();
        // Métrica: ¿llegó al encuentro del balón? Vale haber perseguido el
        // pase en vuelo o estar moviéndose hacia la pelota al controlarla.
        let to_ball = (self.ball.pos - pos).normalized_or(vel);
        let meeting = from_pass || vel.dot(to_ball) > 0.5;
        self.stats.receptions[team] += 1;
        if meeting {
            self.stats.receptions_meeting[team] += 1;
        }
        // El primer toque orientado es de los jugadores de campo: el arquero
        // ya tiene la pelota en las manos y su cuerpo lo maneja la estirada.
        if is_keeper {
            return;
        }
        let rival = self.nearest_opponent_pos(team, pos);
        let goal = self.attacking_goal(team);
        let toward_goal = (goal - pos).normalized_or(Vec2::new(
            self.teams[team].attacking_dir,
            0.0,
        ));
        let away = (pos - rival).normalized_or(toward_goal);
        // Árbol de recepción: proteger si el rival está encima, atacar si hay
        // calle al arco, abrir al costado si no.
        let space_ahead = self.nearest_opponent_distance(team, pos + toward_goal * 6.0);
        let choice =
            crate::decisions::reception_choice(pos.distance(rival), space_ahead, true);
        let oriented = crate::decisions::reception_direction(
            choice,
            toward_goal,
            away,
            pos.y - rival.y,
        );
        let p = &mut self.teams[team].players[index];
       p.close_control_timer = p.close_control_timer.max(0.25);
        // El error del primer toque tuerce la orientación: un control malo deja
        // el cuerpo abierto hacia donde no conviene.
        p.facing = oriented.rotate(signed_error.clamp(-0.9, 0.9));
        // Ventana de control cerrado: el próximo toque se amortigua, más corta
        // si el primer toque fue malo.
        p.close_control_timer = p.close_control_timer.max(0.25 * (1.0 - touch.error * 0.5));
    }

    // -----------------------------------------------------------------
    // Arqueros
    // -----------------------------------------------------------------

    /// Objetivo del arquero: posición bajo los palos, salidas y estiradas.
    ///
    /// Prioridades:
    /// 1. remate en vuelo hacia el arco: se tira a la trayectoria,
    /// 2. centro o balón aéreo al área: sale a cortar si llega antes,
    /// 3. rival con el balón en el área: achica el ángulo o sale en 1v1,
    /// 4. balón suelto cerca: lo toma,
    /// 5. posición base sobre la línea balón-arco.
    pub(super) fn keeper_target(&self, team: usize, index: usize) -> Vec2 {
        let side = self.defending_goal_side(team);
        let goal = self.pitch.goal_center(side);
        let dir = self.teams[team].attacking_dir;
        let ball = self.ball.pos;
        let p = &self.teams[team].players[index];
        let in_box = self.pitch.in_penalty_area(ball, side);
        let owner = self.ball.owner;
        let rival_owns = owner.map(|o| o.team != team).unwrap_or(false);
        let loose = owner.is_none();

        // 0) Tiene el balón: sale jugando hacia la cancha, sin retroceder a su
        // arco. Vale con las manos y con los pies: un arquero que quedó con la
        // pelota pegada a su línea nunca camina hacia adentro del arco (eso
        // terminaba en gol en contra cuando soltaba el balón sobre la línea).
        if owner == Some(crate::ball::PlayerRef { team, player: index }) {
            let to_field = (self.pitch.center() - goal)
                .normalized_or(Vec2::new(dir, 0.0));
            // Punto de reparto: bien adentro del área, abierto al centro.
            let mut spot = goal + to_field * 6.0;
            spot.y += (self.pitch.center().y - spot.y) * 0.35;
            // La profundidad se mantiene en una ventana: nunca sobre la línea
            // de gol (dos metros de margen, para que el balón en sus manos o
            // pies no pueda cruzar el arco). Con las manos, además, nunca más
            // lejos que el punto de reparto: si atrapó un centro adelantado
            // vuelve rápido en vez de quedarse con el arco a sus espaldas. Con
            // los pies puede seguir jugando donde está.
            let min_advance = 2.0;
            let max_advance = if self.keeper_holding_hands[team] {
                6.0
            } else {
                f32::MAX
            };
            let advance = ((p.pos.x - goal.x) * dir).clamp(min_advance, max_advance);
            spot.x = goal.x + dir * advance;
            return self.pitch.clamp_to_pitch(spot);
        }

        // 0.5) Tiro libre defendiendo: el arquero cubre el palo lejano de la
        // barrera y se queda en la línea. Es el estado "move free kick" de la
        // jerarquía: durante la ejecución no sale a achicar como en juego
        // abierto, porque el balón está parado y la barrera ya está armada.
        if let Some(piece) = self.set_piece.as_ref() {
            if piece.kind == crate::engine::RestartKind::FreeKick && piece.team != team {
                let goal = self.pitch.goal_center(side);
                if ball.distance(goal) <= 40.0 {
                    let near_sign = if ball.y >= goal.y { 1.0 } else { -1.0 };
                    let far_post =
                        Vec2::new(goal.x, goal.y - near_sign * self.pitch.goal_width / 2.0);
                    // Sobre la línea, dos tercios hacia el palo lejano.
                    let spot = goal.lerp(far_post, 0.6);
                    return self.pitch.clamp_to_pitch(spot);
                }
            }
        }

        // 1) Remate en vuelo hacia el arco: se tira a la trayectoria. La
        // posición lateral es la del cruce estimado, no la del balón actual.
        // La lectura balística integra gravedad, arrastre y Magnus sobre una
        // copia del balón (~48 pasos): anticipa también los remates con efecto.
        if loose {
            let physics = self.effective_physics();
            if let Some(read) =
                crate::spatial::read_shot(&self.ball, p.pos, goal.x, goal.y, &physics)
            {
                if read.time < 1.2 && (read.on_target || (read.cross_y - goal.y).abs() < 8.0) {
                    let y = read.cross_y.clamp(goal.y - 9.0, goal.y + 9.0);
                    return self.pitch.clamp_to_pitch(Vec2::new(goal.x + dir * 0.55, y));
                }
            }
        }

        // 1.5) Córner contra: el arco manda sobre cualquier otra urgencia. El
        // arquero se queda en la línea o en el área chica, sobre la bisectriz,
        // y sólo sale si el balón cae a su alcance real y llega antes que el
        // rival. Perseguir un centro lejano dejaba el arco vacío.
        if self.corner_defence_active(team) {
            return self.corner_keeper_target(team, index);
        }

        // 2) Centro o balón aéreo que cae en el área: sale a cortar. Basta que
        // el punto de caída esté en el área: el balón puede venir todavía de
        // afuera cuando se decide la salida.
        if loose && self.ball.is_airborne() {
            let landing = self.ball_landing_point();
            if self.pitch.in_penalty_area(landing, side) {
                let mine = p.pos.distance(landing);
                let rival = self.nearest_opponent_distance(team, landing);
                // Posición futura del balón cuando el arquero llegue: la altura
                // a la que lo jugaría si sale ahora.
                let meeting = mine / p.effective_speed().max(1.0);
                let situation = crate::decisions::KeeperSituation {
                    height: self.ball_future_height(meeting),
                    speed: self.ball.speed(),
                    in_box: true,
                    hands_allowed: self.keeper_hands_allowed(team),
                    most_near: mine < rival + 2.5,
                    intercepted: rival < mine - 0.1,
                    ..crate::decisions::KeeperSituation::from_ball(
                        p.facing,
                        landing,
                        p.pos,
                        self.ball.height,
                        self.ball.speed(),
                    )
                };
                // La jerarquía decide: sale a cortar, bloquea cerca o se queda
                // cubriendo el arco. No sale de la nada: sólo si el árbol lo
                // manda.
                match crate::decisions::keeper_decision(&situation) {
                    crate::decisions::KeeperDecision::Press
                    | crate::decisions::KeeperDecision::Block
                    | crate::decisions::KeeperDecision::BlockLate => {
                        return self.pitch.clamp_to_pitch(landing);
                    }
                    _ => {}
                }
            }
        }

        // 3) Rival con el balón en el área: achica o sale en 1v1.
        if rival_owns {
            let carrier_ref = owner.unwrap();
            let carrier = self.teams[carrier_ref.team].players[carrier_ref.player].pos;
            if in_box {
                let d_goal = carrier.distance(goal);
                let d_keeper = p.pos.distance(carrier);
                // Un compañero de campo más cerca que el arquero: no es un
                // 1v1, el arquero cubre el arco y no abandona la línea.
                let mate_closer = self.teams[team].players.iter().enumerate().any(|(i, q)| {
                    i != index
                        && q.on_pitch
                        && !q.sent_off
                        && !q.is_goalkeeper()
                        && q.pos.distance(carrier) < d_keeper - 0.5
                });
                // 1v1: sale a achicar el ángulo. Sólo eso: se para sobre la
                // línea balón-arco a una distancia que cierra el tiro, sin
                // ir al bulto ni dejarse pasar.
                if d_goal < 12.0 && !mate_closer {
                    return self.one_on_one_spot(team, index, carrier);
                }
                // Achicar el ángulo: se para sobre la línea balón-arco, más
                // adelante cuanto más cerca está el balón del arco.
                let depth = (1.2 + d_goal * 0.45).clamp(1.2, 7.0);
                let t = (depth / d_goal.max(1.0)).clamp(0.03, 0.55);
                let mut pos = goal.lerp(carrier, t);
                pos.y = pos.y.clamp(goal.y - 6.0, goal.y + 6.0);
                return self.pitch.clamp_to_pitch(pos);
            }
        }

        // 4) Balón suelto cerca del arco o del arquero: sale a tomarlo si llega
        // antes que el rival, aunque esté fuera del área. Un balón aéreo se
        // busca en su punto de caída; fuera del área no puede usar las manos
        // (Ley 12) y lo juega con los pies o el cuerpo.
        if loose {
            let meeting = if self.ball.is_airborne() {
                self.ball_landing_point()
            } else {
                ball
            };
            let scale = self.pitch.scale();
            let in_own_half = (meeting.x - self.pitch.center().x) * dir <= 0.0;
            let near_box = self.pitch.penalty_area_margin(meeting, side)
                >= -LOOSE_BALL_BOX_MARGIN * scale;
            let distance = p.pos.distance(meeting);
            if in_own_half && near_box && distance <= LOOSE_BALL_RADIUS * scale {
                // Se compara tiempo de llegada (distancia / velocidad), no sólo
                // distancia: el arquero suele ser más lento que el delantero.
                let keeper_time = distance / p.effective_speed().max(1.0);
                let rival_time = self.teams[1 - team]
                    .players
                    .iter()
                    .filter(|q| q.on_pitch && !q.sent_off)
                    .map(|q| q.pos.distance(meeting) / q.effective_speed().max(1.0))
                    .fold(f32::INFINITY, f32::min);
                if keeper_time + LOOSE_BALL_HEAD_START <= rival_time {
                    return self.pitch.clamp_to_pitch(meeting);
                }
            }
        }

        // 5) Posición base: bisectriz dinámica del ángulo de tiro. Cuanto más
        // lejos está el balón, más se adelanta para barrer el área. Con la
        // línea defensiva alta acompaña: un arquero que se queda en la línea
        // con su equipo jugando 50 m adelante regala toda la espalda.
        let distance = ball.distance(goal);
        let sweep = (self.coordinated_line_advance(team) * 0.15).clamp(0.0, 6.0);
        let depth = (1.2 + distance * 0.05 + sweep).clamp(0.8, 4.8 + sweep);
        let near_sign = if ball.y >= goal.y { 1.0 } else { -1.0 };
        let near_post = Vec2::new(goal.x, goal.y + near_sign * self.pitch.goal_width / 2.0);
        let far_post = Vec2::new(goal.x, goal.y - near_sign * self.pitch.goal_width / 2.0);
        let mut pos = crate::spatial::keeper_bisector(ball, goal, near_post, far_post, depth);
        pos.y = pos.y.clamp(goal.y - 5.0, goal.y + 5.0);
        self.pitch.clamp_to_pitch(pos)
    }

    /// Altura estimada del balón dentro de `seconds`: vuelo vertical con la
    /// gravedad del partido (si ya cayó, queda a ras del piso).
    pub(super) fn ball_future_height(&self, seconds: f32) -> f32 {
        let gravity = self.effective_physics().gravity.max(0.1);
        (self.ball.height + self.ball.vertical_velocity * seconds
            - 0.5 * gravity * seconds * seconds)
            .max(0.0)
    }

    /// Segundos que le quedan al balón en el aire hasta tocar el piso.
    pub(super) fn ball_time_to_landing(&self) -> f32 {
        let gravity = self.effective_physics().gravity.max(0.1);
        let height = self.ball.height.max(0.0);
        let vertical = self.ball.vertical_velocity;
        ((vertical + (vertical * vertical + 2.0 * gravity * height).sqrt()) / gravity).max(0.0)
    }

    /// ¿Se está defendiendo un córner, en la espera o con el centro en vuelo?
    ///
    /// El reinicio deja `restart_origin` con el córner hasta que otro jugador
    /// toca el balón, así que la jugada se reconoce también después del saque.
    fn corner_defence_active(&self, team: usize) -> bool {
        if let Some(piece) = self.set_piece.as_ref() {
            if piece.kind == crate::engine::RestartKind::Corner {
                return piece.team != team;
            }
        }
        if self
            .restart_origin
            .map(|(kind, taker)| {
                kind == crate::engine::RestartKind::Corner && taker.team != team
            })
            .unwrap_or(false)
        {
            return true;
        }
        // El resguardo sigue al córner ya jugado (primer toque, segundo balón):
        // sólo mientras el balón está en la zona del arco.
        let goal = self.pitch.goal_center(self.defending_goal_side(team));
        self.corner_guard[team] > 0.0 && self.ball.pos.distance(goal) < 35.0
    }

    /// Posición del arquero defendiendo un córner: cubre el arco y sólo sale a
    /// reclamar un balón que cae dentro de su alcance real, sin rival que llegue
    /// antes. La salida queda acotada al área chica.
    fn corner_keeper_target(&self, team: usize, index: usize) -> Vec2 {
        let side = self.defending_goal_side(team);
        let goal = self.pitch.goal_center(side);
        let dir = self.teams[team].attacking_dir;
        let p = &self.teams[team].players[index];
        let ball = self.ball.pos;
        let near_sign = if ball.y >= goal.y { 1.0 } else { -1.0 };
        // Punto base: centrado sobre la boca, apenas adelantado y levemente
        // volcado al palo lejano del córner (PES). El primer palo lo cubren
        // los marcadores, así que el arquero tapa el espacio libre donde el
        // centro rara vez encuentra a un defensor.
        let mut home = Vec2::new(goal.x - dir * 1.2, goal.y - near_sign * 1.0);
        home.y = home.y.clamp(goal.y - 4.0, goal.y + 4.0);
        let home = self.pitch.clamp_to_pitch(home);
        // Salida sólo si el balón va a caer a su alcance y llega antes: mismo
        // criterio que la salida a un centro, con el techo del área chica.
        if self.ball.owner.is_none() && self.ball.is_airborne() {
            let landing = self.ball_landing_point();
            if self.pitch.in_penalty_area(landing, side) {
                let distance = p.pos.distance(landing);
                let flight = self.ball_time_to_landing();
                let arrival = distance / p.effective_speed().max(1.0);
                let rival = self.nearest_opponent_distance(team, landing);
                let reachable = distance <= CORNER_CLAIM_RADIUS
                    && arrival <= flight + 0.1
                    && rival >= distance - 0.2;
                if reachable {
                    return self.pitch.clamp_to_pitch(landing);
                }
            }
        }
        // Rival con el balón en el área: se cubre el ángulo sin abandonar el
        // área chica.
        if let Some(owner) = self.ball.owner {
            if owner.team != team {
                let carrier = self.teams[owner.team].players[owner.player].pos;
                let to_carrier = (carrier - goal).normalized_or(Vec2::new(dir, 0.0));
                return self.pitch.clamp_to_pitch(goal + to_carrier * 1.6);
            }
        }
        // Balón suelto dentro del área chica y sin rival más cerca: es suyo.
        if self.ball.owner.is_none() && ball.distance(goal) <= self.pitch.goal_area_depth {
            let rival = self.nearest_opponent_distance(team, ball);
            if p.pos.distance(ball) <= rival + 0.5 {
                return self.pitch.clamp_to_pitch(ball);
            }
        }
        home
    }

    /// Predice dónde cruzará el arco propio un balón en vuelo y en cuánto
    /// tiempo. Sólo devuelve algo si va hacia el arco y pasará cerca del marco:
    /// es la lectura que ordena la estirada. El cálculo avanza una copia del
    /// balón con la física real, así que rebotes y comba cuentan.
    pub(super) fn keeper_shot_prediction(&self, team: usize) -> Option<(f32, f32)> {
        if self.ball.owner.is_some() {
            return None;
        }
        let side = self.defending_goal_side(team);
        let goal = self.pitch.goal_center(side);
        let physics = self.effective_physics();
        let mut probe = self.ball.clone();
        let dt = 1.0 / 60.0;
        let margin = self.pitch.goal_width / 2.0 + 2.0;
        for step in 1..=75u32 {
            probe.step(dt, &physics);
            let crossed = match side {
                GoalSide::Left => probe.pos.x <= 0.9,
                GoalSide::Right => probe.pos.x >= self.pitch.length - 0.9,
            };
            if crossed {
                if (probe.pos.y - goal.y).abs() <= margin {
                    return Some((probe.pos.y, step as f32 * dt));
                }
                return None;
            }
            if probe.speed() < 1.5 {
                return None;
            }
        }
        None
    }

    /// Compromete la estirada del arquero hacia `point`: pose, dirección y
    /// empuje. La llama el motor cuando el balón entra en su alcance.
    pub(super) fn commit_keeper_dive(&mut self, team: usize, keeper: usize, point: Vec2) {
        let gk_pos = self.teams[team].players[keeper].pos;
        let dive = (point - gk_pos).normalized_or(Vec2::new(
            0.0,
            if point.y >= gk_pos.y { 1.0 } else { -1.0 },
        ));
        // La estirada va hacia el balón, pero el cuerpo no queda de espaldas a
        // la cancha: la orientación se corrige hacia el campo.
        let facing = self.keeper_field_facing(team, keeper, dive);
        let p = &mut self.teams[team].players[keeper];
        p.dive_dir = dive;
        p.dive_timer = p.dive_timer.max(KEEPER_DIVE_SECONDS);
        p.facing = facing;
        self.stats.keeper_dives[team] += 1;
    }

    /// Orientación del arquero hacia la cancha: nunca de espaldas a su arco.
    ///
    /// `wanted` es la dirección natural del gesto (la estirada, la carrera,
    /// el despeje). Si apunta hacia el arco propio se corrige hacia afuera,
    /// mezclándola con la salida para que el giro sea creíble y no un tirón de
    /// 180°: el arquero que atajó mira el campo y el balón que tiene en las
    /// manos queda delante del pecho, no entre él y su arco.
    pub(super) fn keeper_field_facing(
        &self,
        team: usize,
        keeper: usize,
        wanted: Vec2,
    ) -> Vec2 {
        let goal = self.pitch.goal_center(self.defending_goal_side(team));
        let pos = self.teams[team].players[keeper].pos;
        let dir = self.teams[team].attacking_dir;
        Self::keeper_field_facing_at(goal, dir, pos, wanted)
    }

    /// Variante pura de [`Self::keeper_field_facing`] para usarla desde el
    /// movimiento con la posición ya calculada (sin préstamo del jugador).
    pub(super) fn keeper_field_facing_at(
        goal: Vec2,
        dir: f32,
        pos: Vec2,
        wanted: Vec2,
    ) -> Vec2 {
        let to_field = (pos - goal)
            .normalized_or(Vec2::new(dir, 0.0));
        let wanted = wanted.normalized_or(to_field);
        // La componente sobre la línea de gol tiene que salir siempre hacia la
        // cancha. Mirar sólo el ángulo con `to_field` no alcanza: un arquero
        // parado junto al palo tiene un `to_field` casi lateral, y una mirada
        // hacia el arco pasaba como "al campo" porque el costado pesaba más.
        // Con la pelota en sus manos esa mirada terminaba soltándola hacia su
        // propia puerta.
        let outward = Vec2::new(dir, 0.0);
        let forward = wanted.dot(outward).max(0.3);
        let lateral = Vec2::new(0.0, wanted.y);
        let corrected = (outward * forward + lateral).normalized_or(to_field);
        if corrected.dot(to_field) >= 0.0 {
            return corrected;
        }
        to_field
    }

    /// ¿La IA del arquero debería soltar el balón al piso ya?
    ///
    /// Se acerca a la línea del área con la pelota en las manos: si la carrera
    /// lo saca del área en el próximo metro y medio (o está pegado al borde),
    /// conviene jugar con los pies antes de cometer mano.
    pub(super) fn keeper_should_release(&self, team: usize, keeper: usize) -> bool {
        let p = &self.teams[team].players[keeper];
        let side = self.defending_goal_side(team);
        if !self.pitch.in_penalty_area(p.pos, side) {
            return false;
        }
        if p.vel.length() > 0.4 {
            let ahead = p.pos + p.vel.normalized_or_zero() * super::KEEPER_RELEASE_LOOKAHEAD;
            if !self.pitch.in_penalty_area(ahead, side) {
                return true;
            }
        }
        self.pitch.penalty_area_margin(p.pos, side) < 0.8
    }

    /// Salida del arquero a cortar un centro o un balón aéreo al área.
    ///
    /// Si llegó primero, toma el balón con las manos; si viene fuerte o lejos
    /// del cuerpo, lo despeja de puños. Sólo aplica dentro de su área y con
    /// altura de manos: es la parte del juego del arquero que antes no existía
    /// (el arquero esperaba el rebote en la línea).
    pub(super) fn keeper_claim_cross(&mut self) -> bool {
        if self.ball.owner.is_some() {
            return false;
        }
        if self.ball.height < 0.35 || self.ball.height > super::KEEPER_HANDS_HEIGHT {
            return false;
        }
        for t in 0..2 {
            let Some(gk) = self.teams[t].goalkeeper_index() else {
                continue;
            };
            // Con una cesión de un compañero no puede tomar el balón con las
            // manos: la juega con los pies (Ley 12).
            if !self.keeper_hands_allowed(t) {
                continue;
            }
            // El arquero no "ataja" su propio saque.
            if self.ball.last_touch == Some(crate::ball::PlayerRef { team: t, player: gk }) {
                continue;
            }
            let side = self.defending_goal_side(t);
            let gk_pos = self.teams[t].players[gk].pos;
            if !self.pitch.in_penalty_area(gk_pos, side) {
                continue;
            }
            // Un remate inminente al arco lo maneja la lógica de atajada.
            if let Some((_, time)) = self.keeper_shot_prediction(t) {
                if time < 0.8 {
                    continue;
                }
            }
            let ball = self.ball.pos;
            let distance = gk_pos.distance(ball);
            let reach = 1.5 + self.ball.height * 0.35;
            if distance > reach {
                continue;
            }
            // Sólo si no hay un rival más cerca: no se lleva una patada.
            let rival = self.nearest_opponent_distance(t, ball);
            if rival < distance - 0.1 {
                continue;
            }
            // Árbol del arquero: la jerarquía decide entre salir, bloquear,
            // despejar de puños o quedarse (ARQ-01).
            let facing = self.teams[t].players[gk].facing;
            let situation = crate::decisions::KeeperSituation {
                in_box: true,
                // Ya se comprobó `keeper_hands_allowed`: acá puede usar las manos.
                hands_allowed: true,
                most_near: rival >= distance - 0.1,
                intercepted: rival < distance - 0.1,
                penalty: self.pending_penalty.is_some(),
                ..crate::decisions::KeeperSituation::from_ball(
                    facing,
                    ball,
                    gk_pos,
                    self.ball.height,
                    self.ball.speed(),
                )
            };
            let decision = crate::decisions::keeper_decision(&situation);
            if matches!(
                decision,
                crate::decisions::KeeperDecision::BasePosition
                    | crate::decisions::KeeperDecision::MoveFreeKick
                    | crate::decisions::KeeperDecision::SavingMove
            ) {
                // La estirada ante un remate la resuelve el motor de atajada.
                continue;
            }
            let choice = decision.legacy_choice(self.ball.height, distance);
            let reflexes = self.teams[t].players[gk].attributes.gk_reflexes as f32;
            let skill = self.difficulty_params(t).keeper;
            // Un bloqueo es un balón que llega al cuerpo: más fácil de manos.
            // Un bloqueo tardío ya pasó el primer eje: más difícil.
            let catch_bias = match decision {
                crate::decisions::KeeperDecision::Block => 1.15,
                crate::decisions::KeeperDecision::BlockLate => 0.85,
                _ => 1.0,
            };
            let mut catch_p = ((0.35 + reflexes / 220.0) * skill
                + (1.0 - self.ball.speed() / 40.0).clamp(-0.2, 0.5)
                - (distance / reach.max(0.1)) * 0.2)
                .clamp(0.15, 0.92)
                * catch_bias;
            // Un balón alto y lejos del cuerpo se despeja de puños más veces.
            if choice == crate::decisions::KeeperChoice::Punch {
                catch_p *= 0.45;
            }
            let dive = (ball - gk_pos).normalized_or(Vec2::new(0.0, 1.0));
            if self.rng.chance(catch_p) {
                let goal = self.pitch.goal_center(side);
                if gk_pos.distance(goal) > 6.0 {
                    self.stats.keeper_rushes[t] += 1;
                }
                self.stats.keeper_claims[t] += 1;
                self.claim_ball_with_hands(t, gk, dive);
            } else {
                // Puñetazo: el balón sale lejos del arco y de la cabeza.
                self.stats.keeper_parries[t] += 1;
                let goal = self.pitch.goal_center(side);
                let away = (ball - goal).normalized_or(Vec2::X);
                let lateral = if ball.y < goal.y { -1.0 } else { 1.0 };
                self.ball.velocity =
                    (away * 0.7 + Vec2::new(0.0, lateral * 0.55)).normalized_or(away) * 15.0;
                self.ball.vertical_velocity = 4.5;
                self.ball.height = 1.2;
                self.ball.last_touch = Some(crate::ball::PlayerRef { team: t, player: gk });
                self.commit_keeper_dive(t, gk, ball);
                self.teams[t].players[gk].jump_timer = 0.3;
            }
            return true;
        }
        false
    }

    // -----------------------------------------------------------------
    // Apoyo y presión
    // -----------------------------------------------------------------

    /// Puesto de apoyo para un compañero sin balón.
    ///
    /// Prueba varios puntos alrededor del portador y elige el que está en una
    /// línea de pase limpia, libre de marca y a una distancia útil: el primer
    /// apoyo ofrece una salida segura (atrás/lateral); el segundo, una opción
    /// de progresión. Es lo que reemplaza "todos corren hacia adelante".
    pub(super) fn support_spot(
        &self,
        team: usize,
        index: usize,
        carrier: Vec2,
        rank: usize,
    ) -> Option<Vec2> {
        let p = &self.teams[team].players[index];
        if p.is_goalkeeper() {
            return None;
        }
        let dir = self.teams[team].attacking_dir;
        let forward = Vec2::new(dir, 0.0);
        let offside = self.offside_line(team);
        // Radios y ángulos (radianes respecto de la dirección de ataque).
        let (radius, angles): (f32, &[f32]) = if rank == 0 {
            (11.0, &[-0.95, 0.95, -0.5, 0.5, 2.7])
        } else {
            (15.0, &[0.35, -0.35, 0.75, -0.75, 2.9])
        };
        let mut best: Option<(Vec2, f32)> = None;
        for angle in angles {
            let spot = self.pitch.clamp_to_pitch(carrier + forward.rotate(*angle) * radius);
            // No quedar adelantado ni pisar el área sin intención.
            if (spot.x - offside) * dir > -0.5 {
                continue;
            }
            let lane = self.pass_lane_clear(team, carrier, spot);
            let openness = self.nearest_opponent_distance(team, spot).min(14.0);
            let progress = (spot.x - carrier.x) * dir;
            // Amontonarse no sirve: se castiga el compañero encima.
            let crowded = self.teams[team]
                .players
                .iter()
                .enumerate()
                .filter(|(i, q)| {
                    *i != index && q.on_pitch && !q.sent_off && !q.is_goalkeeper()
                })
                .filter(|(_, q)| q.pos.distance(spot) < 5.0)
                .count() as f32;
            let mut score = openness * 1.55 + if lane { 7.0 } else { -9.0 };
            score += if rank == 0 {
                // Salida segura: mejor atrás o a la par, nunca del todo atrás
                // (el pase hacia el arco propio es peligroso).
                -progress * 0.35
            } else {
                progress * 0.30
            };
            score -= crowded * 5.0;
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((spot, score));
            }
        }
        best.map(|(spot, _)| spot)
    }

    /// Rango del jugador entre los compañeros de campo más cercanos al
    /// portador (0 = el apoyo más próximo).
    pub(super) fn support_rank(&self, team: usize, index: usize, carrier: Vec2) -> Option<usize> {
        let mut mates: Vec<(usize, f32)> = self.teams[team]
            .players
            .iter()
            .enumerate()
            .filter(|(i, q)| {
                q.on_pitch && !q.sent_off && !q.is_goalkeeper() && *i != index
            })
            .map(|(i, q)| (i, q.pos.distance(carrier)))
            .collect();
        // El propio jugador entra en la lista para poder ubicar su rango:
        // se agrega su distancia real sin duplicarlo.
        let own = &self.teams[team].players[index];
        if own.on_pitch && !own.sent_off && !own.is_goalkeeper() {
            mates.push((index, own.pos.distance(carrier)));
        }
        mates.sort_by(|a, b| {
            a.1.partial_cmp(&b.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.0.cmp(&b.0))
        });
        mates.iter().position(|(i, _)| *i == index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{MatchConfig, MatchEngine, MatchPhase};
    use crate::geometry;
    use crate::player::DIVE_SPEED_FACTOR;
    use rb_data::World;

    fn engine(seed: u64) -> MatchEngine {
        let world = World::sample();
        let mut ids: Vec<_> = world.teams.keys().copied().collect();
        ids.sort();
        let config = MatchConfig::friendly(&world, ids[0], ids[1], seed);
        let mut e = MatchEngine::new(&world, config);
        e.set_time_scale(1.0);
        e.phase = MatchPhase::Playing;
        e
    }

    fn outfield(e: &MatchEngine, team: usize) -> Vec<usize> {
        e.teams[team]
            .on_pitch_indices()
            .into_iter()
            .filter(|i| !e.teams[team].players[*i].is_goalkeeper())
            .collect()
    }

    fn keeper(e: &MatchEngine, team: usize) -> usize {
        e.teams[team].goalkeeper_index().expect("hay arquero")
    }

    /// Deja al equipo 1 lejos para que no interfiera en las pruebas.
    fn clear_rivals(e: &mut MatchEngine, team: usize) {
        let far = if e.teams[1 - team].attacking_dir > 0.0 {
            Vec2::new(100.0, 34.0)
        } else {
            Vec2::new(5.0, 34.0)
        };
        for i in 0..e.teams[1 - team].players.len() {
            if e.teams[1 - team].players[i].on_pitch {
                e.teams[1 - team].players[i].pos = far;
                e.teams[1 - team].players[i].target = far;
            }
        }
    }

    #[test]
    fn a_pass_in_flight_sends_the_receiver_to_the_ball() {
        let mut e = engine(3);
        let receiver = outfield(&e, 0)[3];
        e.ball.owner = None;
        e.ball.pos = e.teams[0].players[receiver].pos + Vec2::new(-8.0, 2.0);
        e.ball.velocity = Vec2::new(10.0, -1.0);
        e.ball.height = 0.0;
        e.ball.vertical_velocity = 0.0;
        e.track_pass_flight(0, receiver, e.ball.pos + Vec2::new(6.0, 0.0));
        let target = e.receiver_target(0, receiver).expect("el receptor ajusta");
        // El objetivo cae sobre la trayectoria del balón (no en el puesto).
        let future = e.ball.pos + e.ball.velocity * 0.5;
        let to_path = geometry::point_segment_distance(target, e.ball.pos, future);
        assert!(to_path < 3.5, "objetivo {target:?} lejos de la trayectoria ({to_path})");
        assert!(
            target.distance(e.ball.pos)
                < e.teams[0].players[receiver].pos.distance(e.ball.pos) + 4.0,
            "el receptor va al encuentro, no se desentiende"
        );
    }

    #[test]
    fn without_a_pass_the_receiver_returns_to_his_post() {
        let mut e = engine(4);
        let receiver = outfield(&e, 0)[3];
        e.ball.owner = None;
        e.ball.pos = e.teams[0].players[receiver].pos + Vec2::new(-8.0, 2.0);
        e.ball.velocity = Vec2::new(10.0, -1.0);
        assert_eq!(e.receiver_target(0, receiver), None);
    }

    #[test]
    fn the_receiver_actually_controls_the_pass() {
        let mut e = engine(5);
        let receiver = outfield(&e, 0)[4];
        clear_rivals(&mut e, 0);
        // Los demás compañeros, lejos de la jugada.
        for i in 0..e.teams[0].players.len() {
            if i != receiver && e.teams[0].players[i].on_pitch {
                e.teams[0].players[i].pos = Vec2::new(8.0, 8.0 + i as f32);
            }
        }
        e.teams[0].players[receiver].pos = Vec2::new(55.0, 34.0);
        e.teams[0].players[receiver].target = Vec2::new(55.0, 34.0);
        e.ball.owner = None;
        e.ball.pos = Vec2::new(47.0, 34.0);
        e.ball.velocity = Vec2::new(13.0, 0.0);
        e.ball.height = 0.0;
        e.ball.vertical_velocity = 0.0;
        e.track_pass_flight(0, receiver, Vec2::new(55.0, 34.0));
        let mut controlled = false;
        for _ in 0..90 {
            e.step(1.0 / 60.0);
            if e.ball.owner == Some(crate::ball::PlayerRef { team: 0, player: receiver }) {
                controlled = true;
                break;
            }
        }
        assert!(controlled, "el receptor debería ir al balón y controlarlo");
        assert!(e.stats.receptions[0] > 0);
    }

    #[test]
    fn a_shot_on_target_pulls_the_keeper_to_the_trajectory() {
        let mut e = engine(6);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        // Remate desde 14 m, ligeramente desviado del centro del arco.
        e.ball.owner = None;
        e.ball.pos = Vec2::new(goal.x + 14.0, goal.y + 2.0);
        e.ball.velocity = Vec2::new(-22.0, -0.8);
        e.ball.height = 0.4;
        e.ball.vertical_velocity = 0.5;
        let (cross_y, time) = e.keeper_shot_prediction(0).expect("ve el remate");
        assert!(time < 1.2);
        let target = e.keeper_target(0, gk);
        assert!(
            (target.y - cross_y).abs() < 2.5,
            "el arquero va al cruce {cross_y}, no a {target:?}"
        );
        assert!(target.distance(goal) < 3.0, "no se adelanta de más");
    }

    #[test]
    fn keeper_dives_commit_a_real_stretch() {
        let mut e = engine(7);
        let gk = keeper(&e, 0);
        let gk_pos = e.teams[0].players[gk].pos;
        e.commit_keeper_dive(0, gk, gk_pos + Vec2::new(0.5, 2.0));
        assert!(e.teams[0].players[gk].dive_timer > 0.0);
        assert_eq!(e.stats.keeper_dives[0], 1);
        // La estirada mueve al arquero más rápido que correr: en pocos pasos
        // cubre un par de metros hacia el balón.
        let start = e.teams[0].players[gk].pos;
        for _ in 0..10 {
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
        }
        let covered = e.teams[0].players[gk].pos.distance(start);
        assert!(covered > 0.5, "la estirada debe desplazar al arquero: {covered}");
        // La estirada va más rápido que correr: invariante de diseño que se
        // verifica al compilar, no en tiempo de ejecución.
        const { assert!(DIVE_SPEED_FACTOR > 1.0) };
    }

    #[test]
    fn a_retreating_keeper_still_faces_the_field() {
        let mut e = engine(21);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        // El arquero retrocede hacia su propio arco.
        e.teams[0].players[gk].pos = Vec2::new(goal.x + 6.0, goal.y);
        e.teams[0].players[gk].target = goal + Vec2::new(2.0, 0.0);
        e.teams[0].players[gk].vel = Vec2::new(-4.0, 0.0);
        e.teams[0].players[gk].facing = Vec2::X;
        for _ in 0..60 {
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
            let p = &e.teams[0].players[gk];
            assert!(
                p.facing.x > 0.2,
                "retrocede sin mirar su propio arco: {:?}",
                p.facing
            );
        }
        let p = &e.teams[0].players[gk];
        assert!(p.pos.x < 5.0, "igual retrocede hacia su arco: {:?}", p.pos);
    }

    #[test]
    fn a_diriless_dive_stretches_in_place_facing_the_field() {
        let mut e = engine(22);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        let start = Vec2::new(goal.x + 3.0, goal.y);
        e.teams[0].players[gk].pos = start;
        e.teams[0].players[gk].facing = Vec2::X;
        e.teams[0].players[gk].dive_timer = 0.45;
        // Estirada sin dirección (atajada al cuerpo, palo no elegido): el
        // arquero no avanza hacia donde mira.
        for _ in 0..27 {
            e.move_players(1.0 / 60.0, 1.0 / 60.0);
            let p = &e.teams[0].players[gk];
            assert!(
                p.facing.x > 0.2,
                "la estirada no lo deja de espaldas: {:?}",
                p.facing
            );
        }
        let p = &e.teams[0].players[gk];
        assert!(
            p.pos.distance(start) < 0.2,
            "sin dirección la estirada no lo arrastra: {:?}",
            p.pos
        );
    }

    #[test]
    fn a_real_shot_makes_the_keeper_dive() {
        let mut e = engine(13);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        e.teams[0].players[gk].pos = Vec2::new(goal.x + 2.0, goal.y);
        e.teams[0].players[gk].target = e.teams[0].players[gk].pos;
        e.ball.owner = None;
        e.ball.pos = Vec2::new(goal.x + 11.0, goal.y + 0.3);
        // Remate fuerte y raso: sigue por encima de la velocidad a la que se
        // puede controlar como un pase cuando llega al arquero.
        e.ball.velocity = Vec2::new(-34.0, -0.2);
        e.ball.height = 0.2;
        e.ball.vertical_velocity = 0.0;
        for _ in 0..40 {
            e.step(1.0 / 60.0);
        }
        assert!(
            e.stats.keeper_dives[0] > 0,
            "el arquero debe intentar la estirada ante un remate al arco"
        );
    }

    #[test]
    fn keeper_comes_out_in_a_one_on_one() {
        let mut e = engine(8);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        let carrier = outfield(&e, 1)[5];
        e.teams[1].players[carrier].pos = Vec2::new(goal.x + 8.0, goal.y + 2.0);
        e.ball.owner = Some(crate::ball::PlayerRef { team: 1, player: carrier });
        e.ball.pos = e.teams[1].players[carrier].pos;
        let target = e.keeper_target(0, gk);
        let depth = target.distance(goal);
        assert!(depth > 2.5, "en un 1v1 sale a achicar: {depth}");
        assert!(depth < 9.0, "sin abandonar el arco: {depth}");
    }

    #[test]
    fn keeper_stays_home_when_the_ball_is_far() {
        let mut e = engine(9);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        e.ball.owner = None;
        e.ball.pos = geometry::CENTER;
        e.ball.velocity = Vec2::ZERO;
        let target = e.keeper_target(0, gk);
        // Barre detrás de la línea pero no deambula: sigue dentro del área.
        assert!(
            target.distance(goal) < 12.0,
            "no deambula lejos del arco: {}",
            target.distance(goal)
        );
    }

    #[test]
    fn keeper_chases_a_loose_ball_outside_his_box_when_he_is_first() {
        let mut e = engine(21);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        // Rivales lejos: el arquero llega mucho antes.
        for (i, p) in e.teams[1].players.iter_mut().enumerate() {
            p.pos = Vec2::new(80.0 + i as f32, 34.0);
            p.target = p.pos;
        }
        e.ball.owner = None;
        // Balón suelto a 18,5 m del arco: 2 m por fuera del área (16,5 m).
        e.ball.pos = Vec2::new(goal.x + 18.5, goal.y);
        e.ball.velocity = Vec2::ZERO;
        e.ball.height = 0.0;
        e.ball.vertical_velocity = 0.0;
        e.teams[0].players[gk].pos = Vec2::new(goal.x + 3.0, goal.y);
        let target = e.keeper_target(0, gk);
        assert!(
            target.distance(e.ball.pos) < 1.0,
            "el arquero debe salir a buscar el balón suelto fuera del área: {target:?} vs {:?}",
            e.ball.pos
        );
    }

    #[test]
    fn keeper_does_not_chase_a_loose_ball_outside_his_box_when_a_rival_is_first() {
        let mut e = engine(22);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        for (i, p) in e.teams[1].players.iter_mut().enumerate() {
            p.pos = Vec2::new(80.0 + i as f32, 34.0);
            p.target = p.pos;
        }
        e.ball.owner = None;
        e.ball.pos = Vec2::new(goal.x + 18.5, goal.y);
        e.ball.velocity = Vec2::ZERO;
        e.ball.height = 0.0;
        e.ball.vertical_velocity = 0.0;
        e.teams[0].players[gk].pos = Vec2::new(goal.x + 3.0, goal.y);
        // Un rival está pegado al balón: llega antes.
        e.teams[1].players[0].pos = Vec2::new(goal.x + 19.0, goal.y);
        let target = e.keeper_target(0, gk);
        assert!(
            target.distance(e.ball.pos) > 3.0,
            "si el rival llega antes, el arquero no deja el arco: {target:?}"
        );
    }

    #[test]
    fn a_keeper_collecting_a_loose_ball_outside_his_box_does_not_commit_handball() {
        let mut e = engine(23);
        let gk = keeper(&e, 0);
        // Arquero a 18 m de su arco: fuera de los 16,5 m del área.
        e.teams[0].players[gk].pos = Vec2::new(18.0, 34.0);
        e.teams[0].players[gk].target = e.teams[0].players[gk].pos;
        for i in 0..e.teams[0].players.len() {
            if i != gk {
                e.teams[0].players[i].pos = Vec2::new(60.0 + i as f32, 8.0);
            }
        }
        for (i, p) in e.teams[1].players.iter_mut().enumerate() {
            p.pos = Vec2::new(70.0 + i as f32, 60.0);
            p.target = p.pos;
        }
        e.ball.owner = None;
        e.ball.pos = Vec2::new(18.4, 34.0);
        e.ball.velocity = Vec2::ZERO;
        e.ball.height = 0.0;
        e.ball.vertical_velocity = 0.0;
        e.ball.last_touch = Some(crate::ball::PlayerRef { team: 1, player: 0 });
        e.update_possession();
        assert_eq!(
            e.ball.owner,
            Some(crate::ball::PlayerRef { team: 0, player: gk }),
            "el arquero controla el balón suelto con los pies"
        );
        assert!(
            !e.keeper_holding_hands[0],
            "fuera del área no se toma el balón con las manos"
        );
        let before = e.events().len();
        e.update_keeper_hold(0.1);
        assert!(
            !e.events()[before..]
                .iter()
                .any(|ev| matches!(ev.kind, crate::events::MatchEventKind::Handball { .. })),
            "no debe cobrarse mano"
        );
    }

    #[test]
    fn keeper_claims_a_cross_that_reaches_his_hands() {
        let mut e = engine(10);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        e.ball.owner = None;
        e.ball.pos = Vec2::new(goal.x + 4.0, goal.y + 1.0);
        e.ball.velocity = Vec2::new(2.0, 0.5);
        e.ball.height = 1.2;
        e.ball.vertical_velocity = -0.5;
        // El arquero llega al balón.
        e.teams[0].players[gk].pos = e.ball.pos + Vec2::new(0.0, -0.8);
        let handled = e.keeper_claim_cross();
        assert!(handled, "la salida debe resolver el centro");
        assert_eq!(
            e.ball.last_touch,
            Some(crate::ball::PlayerRef { team: 0, player: gk }),
            "el balón queda jugado por el arquero (atrapado o despejado)"
        );
        assert!(
            e.stats.keeper_claims[0] + e.stats.keeper_parries[0] >= 1,
            "se registra la salida"
        );
    }

    #[test]
    fn keeper_does_not_claim_when_a_rival_is_closer() {
        let mut e = engine(11);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        e.ball.owner = None;
        e.ball.pos = Vec2::new(goal.x + 4.0, goal.y + 1.0);
        e.ball.velocity = Vec2::new(2.0, 0.5);
        e.ball.height = 1.2;
        e.ball.vertical_velocity = -0.5;
        e.teams[0].players[gk].pos = e.ball.pos + Vec2::new(0.0, -0.8);
        // Un rival pegado al punto de caída.
        let rival = outfield(&e, 1)[0];
        e.teams[1].players[rival].pos = e.ball.pos + Vec2::new(0.2, 0.1);
        e.ball.last_touch = Some(crate::ball::PlayerRef { team: 0, player: 3 });
        assert!(!e.keeper_claim_cross());
    }

    #[test]
    fn keeper_comes_out_for_a_close_cross_but_not_a_far_one() {
        let mut e = engine(15);
        let gk = keeper(&e, 0);
        let goal = geometry::goal_center(geometry::defending_goal(1.0));
        // Rivales lejos de la jugada: el arquero es el más cercano.
        for i in 0..e.teams[1].players.len() {
            if e.teams[1].players[i].on_pitch {
                e.teams[1].players[i].pos = Vec2::new(100.0, 34.0);
            }
        }
        e.teams[0].players[gk].pos = Vec2::new(goal.x + 1.5, goal.y);
        e.teams[0].players[gk].facing = Vec2::new(1.0, 0.0);
        e.ball.owner = None;
        e.ball.pos = Vec2::new(goal.x + 3.0, goal.y);
        e.ball.velocity = Vec2::new(2.0, 0.0);
        e.ball.height = 3.5;
        e.ball.vertical_velocity = 0.0;
        let landing = e.ball_landing_point();
        let target = e.keeper_target(0, gk);
        assert!(
            target.distance(landing) < 1.5,
            "sale al punto de caída: {target:?} vs {landing:?}"
        );

        // El mismo balón, lejos del área: no abandona su arco.
        e.ball.pos = Vec2::new(goal.x + 22.0, goal.y);
        let landing = e.ball_landing_point();
        let target = e.keeper_target(0, gk);
        assert!(
            target.distance(landing) > 5.0,
            "no sale de su zona: {target:?} vs {landing:?}"
        );
    }

    #[test]
    fn support_offers_a_clear_lane_option_instead_of_only_running_forward() {
        let mut e = engine(12);
        clear_rivals(&mut e, 0);
        let carrier = outfield(&e, 0)[0];
        let support = outfield(&e, 0)[2];
        let carrier_pos = Vec2::new(52.5, 34.0);
        e.teams[0].players[carrier].pos = carrier_pos;
        e.teams[0].players[support].pos = carrier_pos + Vec2::new(6.0, 2.0);
        e.ball.owner = Some(crate::ball::PlayerRef { team: 0, player: carrier });
        e.ball.pos = carrier_pos;
        let rank = e.support_rank(0, support, carrier_pos).expect("es apoyo");
        let spot = e.support_spot(0, support, carrier_pos, rank).expect("hay puesto");
        let distance = spot.distance(carrier_pos);
        assert!(
            (7.0..=20.0).contains(&distance),
            "el apoyo se ofrece a distancia útil: {distance}"
        );
        assert!(
            e.pass_lane_clear(0, carrier_pos, spot),
            "la opción debe estar en una línea de pase limpia"
        );
    }

    #[test]
    fn two_defenders_do_not_mark_the_same_man() {
        let mut e = engine(14);
        // Sólo dos rivales en cancha y dos defensores propios cerca de cada uno.
        for p in e.teams[1].players.iter_mut() {
            p.on_pitch = false;
        }
        e.teams[1].players[0].on_pitch = true;
        e.teams[1].players[0].pos = Vec2::new(50.0, 34.0);
        e.teams[1].players[1].on_pitch = true;
        e.teams[1].players[1].pos = Vec2::new(62.0, 34.0);
        let defenders = outfield(&e, 0);
        let (near, far) = (defenders[0], defenders[1]);
        for i in defenders.iter().skip(2) {
            e.teams[0].players[*i].pos = Vec2::new(6.0, 6.0 + *i as f32);
        }
        e.teams[0].players[near].pos = Vec2::new(51.0, 34.0);
        e.teams[0].players[far].pos = Vec2::new(61.0, 34.0);
        e.ball.pos = Vec2::new(52.5, 34.0);
        let first = e
            .marking_target(0, near, Vec2::new(51.0, 34.0))
            .expect("marca");
        let second = e
            .marking_target(0, far, Vec2::new(61.0, 34.0))
            .expect("marca");
        assert_ne!(
            first.player_id, second.player_id,
            "cada defensor toma un hombre distinto"
        );
    }

    // ------------------------------------------------------------------
    // Arqueros: nunca se mete la pelota en su propio arco (task-138)
    // ------------------------------------------------------------------

    /// El arquero pegado a su línea no suelta el balón hacia su arco: la salida
    /// (con el cuerpo girado hacia el palo) tiene que apuntar a la cancha.
    #[test]
    fn a_keeper_pinned_to_his_line_releases_the_ball_toward_the_field() {
        for team in 0..2usize {
            for seed in 0..3u64 {
                let mut e = engine(seed);
                let gk = keeper(&e, team);
                let goal = e.pitch.goal_center(e.defending_goal_side(team));
                let dir = e.teams[team].attacking_dir;
                e.teams[team].players[gk].pos = goal + Vec2::new(dir * 0.52, 1.4);
                e.teams[team].players[gk].facing = Vec2::new(-dir * 0.5, 0.87);
                e.give_ball_to(team, gk);
                e.fixed_update();
                assert!(
                    (e.ball.pos.x - goal.x) * dir >= 0.5,
                    "equipo {team} semilla {seed}: el arquero suelta el balón hacia la cancha, no hacia su arco: {:?}",
                    e.ball.pos
                );
                assert!(
                    e.ball.velocity.x * dir > 0.0,
                    "equipo {team} semilla {seed}: la velocidad del balón sale hacia la cancha: {:?}",
                    e.ball.velocity
                );
            }
        }
    }

    /// Reproducción del gol en contra: pegado a su línea, con el balón en las
    /// manos y el cuerpo girado hacia el palo, el arquero soltaba el balón hacia
    /// adentro. No puede terminar en gol en contra en ninguna semilla ni arco.
    #[test]
    fn a_keeper_never_carries_the_ball_into_his_own_goal() {
        for team in 0..2usize {
            for seed in 0..3u64 {
                let mut e = engine(seed);
                let gk = keeper(&e, team);
                let goal = e.pitch.goal_center(e.defending_goal_side(team));
                let dir = e.teams[team].attacking_dir;
                e.teams[team].players[gk].pos = goal + Vec2::new(dir * 0.52, 1.4);
                e.teams[team].players[gk].facing = Vec2::new(-dir * 0.5, 0.87);
                e.teams[team].players[gk].target = goal;
                e.give_ball_to(team, gk);
                for step in 0..120 {
                    e.fixed_update();
                    assert_eq!(
                        e.teams[1 - team].score, 0,
                        "equipo {team} semilla {seed}: el arquero se hizo el gol en contra (paso {step})"
                    );
                    assert!(
                        e.ball.pos.x >= 0.0 && e.ball.pos.x <= e.pitch.length,
                        "equipo {team} semilla {seed}: el balón no puede cruzar la línea de fondo con el arquero en posesión: {:?}",
                        e.ball.pos
                    );
                }
            }
        }
    }

    /// Si el arquero quedó con el balón sobre o detrás de la línea, se reanuda
    /// con saque de arco: nunca se acredita un gol en contra por su posesión.
    #[test]
    fn a_keeper_with_the_ball_behind_his_line_is_a_goal_kick_not_a_goal() {
        for defending in 0..2usize {
            let mut e = engine(0);
            let gk = keeper(&e, defending);
            let side = e.defending_goal_side(defending);
            let goal = e.pitch.goal_center(side);
            let dir = e.teams[defending].attacking_dir;
            e.ball.owner = Some(crate::ball::PlayerRef {
                team: defending,
                player: gk,
            });
            e.ball.last_touch = e.ball.owner;
            e.keeper_holding_hands[defending] = true;
            e.ball.pos = goal - Vec2::new(dir * 0.4, 0.0);
            e.ball.height = 1.0;
            e.ball.velocity = Vec2::ZERO;
            assert!(e.check_ball_rules(), "la jugada se resuelve");
            assert_eq!(
                e.teams[1 - defending].score, 0,
                "equipo {defending}: no es gol en contra del arquero"
            );
            assert_eq!(e.restart_kind, crate::engine::RestartKind::GoalKick);
            assert_eq!(e.restart_team, defending);
        }
    }

    // ------------------------------------------------------------------
    // Arqueros: córner contra (task-144)
    // ------------------------------------------------------------------

    /// Escena de un córner contra `defending` ya ejecutado: balón en vuelo a
    /// `from_goal` del arco, rivales lejos salvo los que el test coloque.
    fn corner_in_flight(
        seed: u64,
        defending: usize,
        from_goal: Vec2,
        velocity: Vec2,
        height: f32,
    ) -> MatchEngine {
        let mut e = engine(seed);
        let goal = e.pitch.goal_center(e.defending_goal_side(defending));
        let dir = e.teams[defending].attacking_dir;
        let gk = keeper(&e, defending);
        e.teams[defending].players[gk].pos = goal + Vec2::new(dir * 0.6, 0.0);
        e.teams[defending].players[gk].target = e.teams[defending].players[gk].pos;
        e.teams[defending].players[gk].facing = Vec2::new(dir, 0.0);
        // Rivales al otro lado de la cancha: el arquero es el más cercano.
        let far = Vec2::new(e.pitch.center().x + dir * 40.0, 8.0);
        for i in 0..e.teams[1 - defending].players.len() {
            if e.teams[1 - defending].players[i].on_pitch {
                e.teams[1 - defending].players[i].pos = far;
            }
        }
        e.ball.owner = None;
        e.ball.pos = goal + from_goal;
        e.ball.velocity = velocity;
        e.ball.height = height;
        e.ball.vertical_velocity = 1.0;
        e.restart_origin = Some((
            crate::engine::RestartKind::Corner,
            crate::ball::PlayerRef {
                team: 1 - defending,
                player: 1,
            },
        ));
        e
    }

    /// Un centro de córner que va a caer lejos del arco no saca al arquero de
    /// su área chica aunque sea el más cercano: primero el arco.
    #[test]
    fn a_corner_keeper_does_not_chase_a_cross_beyond_his_box() {
        for defending in 0..2usize {
            for seed in 0..3u64 {
                let mut e = engine(seed);
                let goal = e.pitch.goal_center(e.defending_goal_side(defending));
                let dir = e.teams[defending].attacking_dir;
                e = corner_in_flight(
                    seed,
                    defending,
                    Vec2::new(dir * 6.5, 0.0),
                    Vec2::ZERO,
                    5.0,
                );
                let gk = keeper(&e, defending);
                let target = e.keeper_target(defending, gk);
                assert!(
                    target.distance(goal) <= 2.0,
                    "equipo {defending} semilla {seed}: no sale a un balón fuera de su alcance: {target:?}"
                );
            }
        }
    }

    /// Un balón que cae dentro del área chica sí es suyo: sale a reclamarlo.
    #[test]
    fn a_corner_keeper_claims_a_ball_that_falls_within_his_reach() {
        for defending in 0..2usize {
            let goal = {
                let e = engine(0);
                e.pitch.goal_center(e.defending_goal_side(defending))
            };
            let dir = {
                let e = engine(0);
                e.teams[defending].attacking_dir
            };
            let e = corner_in_flight(0, defending, Vec2::new(dir * 3.0, 0.0), Vec2::ZERO, 4.0);
            let gk = keeper(&e, defending);
            let landing = e.ball_landing_point();
            let target = e.keeper_target(defending, gk);
            assert!(
                target.distance(landing) < 1.0,
                "equipo {defending}: sale al balón alcanzable: {target:?} vs {landing:?}"
            );
            assert!(
                target.distance(goal) <= CORNER_CLAIM_RADIUS + 0.5,
                "equipo {defending}: sin abandonar el área chica"
            );
        }
    }

    /// Con un rival llegando antes al punto de caída, el arquero no sale.
    #[test]
    fn a_corner_keeper_does_not_leave_when_a_rival_arrives_first() {
        for defending in 0..2usize {
            let mut e = corner_in_flight(
                1,
                defending,
                Vec2::new(e_attacking_dir(defending) * 3.0, 0.0),
                Vec2::ZERO,
                3.0,
            );
            let goal = e.pitch.goal_center(e.defending_goal_side(defending));
            let landing = e.ball_landing_point();
            let rival = e.teams[1 - defending]
                .on_pitch_indices()
                .into_iter()
                .find(|i| !e.teams[1 - defending].players[*i].is_goalkeeper())
                .unwrap();
            e.teams[1 - defending].players[rival].pos = landing;
            let gk = keeper(&e, defending);
            let target = e.keeper_target(defending, gk);
            assert!(
                target.distance(goal) <= 2.5,
                "equipo {defending}: no sale si el rival llega antes: {target:?}"
            );
        }
    }

    fn e_attacking_dir(team: usize) -> f32 {
        let e = engine(0);
        e.teams[team].attacking_dir
    }

    /// Atrapó un centro adelantado: el objetivo lo trae de vuelta al área en
    /// vez de dejarlo con el arco a sus espaldas.
    #[test]
    fn a_corner_keeper_returns_to_his_box_after_claiming() {
        for defending in 0..2usize {
            let dir = e_attacking_dir(defending);
            let mut e = corner_in_flight(
                2,
                defending,
                Vec2::new(dir * 4.0, 0.0),
                Vec2::ZERO,
                0.0,
            );
            let goal = e.pitch.goal_center(e.defending_goal_side(defending));
            let gk = keeper(&e, defending);
            e.give_ball_to(defending, gk);
            e.teams[defending].players[gk].pos = goal + Vec2::new(dir * 10.0, 1.0);
            let target = e.keeper_target(defending, gk);
            assert!(
                target.distance(goal) <= 6.1,
                "equipo {defending}: vuelve al área con el balón: {target:?}"
            );
        }
    }

    /// Métrica de la jugada completa: durante un córner contra, mientras el
    /// balón no tiene dueño, el arquero no se aleja más del área chica.
    #[test]
    fn a_corner_against_keeps_the_keeper_in_his_box() {
        for seed in 0..4u64 {
            for defending in 0..2usize {
                let mut e = engine(seed);
                let side = e.defending_goal_side(defending);
                let goal = e.pitch.goal_center(side);
                let corner = Vec2::new(
                    e.pitch.goal_x(side),
                    if seed % 2 == 0 { 0.0 } else { e.pitch.width },
                );
                e.begin_restart(crate::engine::RestartKind::Corner, 1 - defending, corner);
                let mut max_unowned = 0.0f32;
                for _ in 0..900 {
                    e.step(1.0 / 60.0);
                    let gk = keeper(&e, defending);
                    if e.corner_defence_active(defending) && e.ball.owner.is_none() {
                        // Distancia a la línea de gol (eje x): es la que mide si
                        // el arquero abandonó el arco; cubrir la boca en
                        // lateral no cuenta como salir.
                        let dir = e.teams[defending].attacking_dir;
                        let to_line =
                            ((e.teams[defending].players[gk].pos.x - goal.x) * dir).abs();
                        max_unowned = max_unowned.max(to_line);
                    }
                }
                // La salida a reclamar un centro puede llevar al arquero hasta
                // `CORNER_CLAIM_RADIUS` (5,5 m) de su posición base, ~7,5 m de la
                // línea de gol; sigue muy dentro del área (16,5 m) y vuelve al
                // arco en cuanto el balón deja de ser reclamable.
                assert!(
                    max_unowned <= 8.0,
                    "semilla {seed} equipo {defending}: el arquero se fue del arco en el córner: {max_unowned:.2} m"
                );
            }
        }
    }}
