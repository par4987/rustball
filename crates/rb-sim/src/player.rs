//! Jugadores y equipos dentro de un partido.

use rb_core::math::Vec2;
use rb_data::{
    Attributes, Formation, FormationContext, FormationContexts, FormationSlot,
    Player as DataPlayer, PlayerId, Position, Tactics, TeamId, World,
};

use crate::ai::AiRole;
use crate::fitness;
use crate::format::MatchFormat;
use crate::geometry::{self, PitchGeometry};
use crate::skills::{PlayerProfile, PlayerSkills};
use crate::tactics::header_rating;

/// Multiplicador de velocidad cuando el jugador corre a fondo (sprint).
pub const SPRINT_SPEED_FACTOR: f32 = 1.16;
/// Multiplicador extra durante el impulso de gambeta.
pub const BURST_SPEED_FACTOR: f32 = 1.30;
/// Multiplicador de velocidad durante la estirada del arquero: una estirada
/// cubre más terreno que correr en el mismo tiempo.
pub const DIVE_SPEED_FACTOR: f32 = 1.9;

/// Pose coherente del jugador en un instante, derivada de su movimiento y de
/// las animaciones en curso. La usa el render para elegir el sprite o el clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerPose {
    Idle,
    Jog,
    Run,
    Sprint,
    /// Frenando: el objetivo ya está cerca pero todavía lleva velocidad.
    Brake,
    /// Girando en contra de su inercia.
    Turn,
    Kick,
    Header,
    Slide,
    Dive,
}

#[derive(Debug, Clone)]
pub struct MatchPlayer {
    pub player_id: PlayerId,
    pub name: String,
    pub short_name: String,
    pub number: u8,
    pub position: Position,
    pub attributes: Attributes,
    /// Habilidades de jugador y atributos PES (ver [`crate::skills`]).
    ///
    /// El perfil neutro (sin habilidades) no cambia nada: todos los efectos del
    /// motor son multiplicadores que valen 1.0 o bonuses que valen 0.
    pub profile: PlayerProfile,
    /// Altura real del jugador (cm): pesa en el juego aéreo.
    pub height_cm: u16,
    pub on_pitch: bool,
    pub sent_off: bool,
    pub stamina: f32,
    pub pos: Vec2,
    pub vel: Vec2,
    pub facing: Vec2,
    pub target: Vec2,
    pub role: AiRole,
    pub formation_slot: usize,
    pub action_cooldown: f32,
    pub tackle_cooldown: f32,
    /// Espera de reacción de la IA: hasta que llega a 0 no re-evalúa su objetivo.
    pub decision_timer: f32,
    pub yellow_cards: u8,
    /// Faltas leves acumuladas desde la última tarjeta (persistencia, Ley 12).
    /// A la tercera del mismo jugador el árbitro amonesta; la tarjeta lo
    /// devuelve a cero.
    pub fouls_since_card: u8,
    pub minutes_played: f32,
    pub touches: u32,
    /// Sprint activo (control humano o persecución de IA).
    pub sprint: bool,
    /// Segundos restantes de desmarque después de un pase.
    pub run_timer: f32,
    /// Ventana de arranque al espacio (0..): el delantero rompe la línea.
    pub break_timer: f32,
    /// Adelantamiento de la corrida respecto de la línea de offside (m):
    /// positivo es pasarse (riesgo de offside), negativo esperar atrás.
    pub break_line: f32,
    /// Animación de remate en curso (0..0.3 s).
    pub kick_timer: f32,
    /// Impulso de gambeta en curso (0..0.5 s).
    pub burst_timer: f32,
    /// Animación de salto en curso (0..0.35 s), por ejemplo en un cabezazo.
    pub jump_timer: f32,
    /// Animación de estirada del arquero (0..0.4 s).
    pub dive_timer: f32,
    /// Dirección de la estirada en curso: el arquero se lanza hacia el balón.
    pub dive_dir: Vec2,
    /// Lesión: 0 = sano, 1 = leve (juega mermado), 2 = grave (debe salir).
    pub injury: u8,
    /// Barrida en curso (0..0.6 s): no se puede cambiar de dirección.
    pub slide_timer: f32,
    /// Dirección de la barrida.
    pub slide_dir: Vec2,
    /// La barrida en curso ya registró su contacto con un rival: un choque
    /// sostenido no se cuenta ni se cobra dos veces.
    pub slide_contact_done: bool,
    /// Fase del ciclo de toques al llevar la pelota (radianes): evita que el
    /// balón vaya pegado al pie como si fuera un imán.
    pub dribble_phase: f32,
    /// Está cubriendo la pelota con el cuerpo entre el balón y un rival.
    pub shielding: bool,
    /// Ventana de control cerrado: el próximo primer toque es más seguro.
    pub close_control_timer: f32,
    // -- estadísticas del partido --
    pub goals: u8,
    pub assists: u8,
    pub shots: u16,
    pub passes: u16,
    pub tackles: u16,
    pub saves: u16,
    /// Ya jugó en este partido (titular o entró desde el banco). Un jugador que
    /// salió no puede volver a entrar (Ley 3).
    pub has_played: bool,
}

impl MatchPlayer {
    pub fn from_data(player: &DataPlayer, formation_slot: usize) -> Self {
        // `rb-data` todavía no expone el catálogo de habilidades: sin perfil el
        // jugador se comporta como siempre. Ver
        // [`PlayerProfile::from_data_player`].
        let profile = PlayerProfile::from_data_player(player).unwrap_or_default();
        Self::from_data_with_profile(player, formation_slot, profile)
    }

    /// Igual que [`MatchPlayer::from_data`] pero con un perfil de habilidades
    /// explícito (lo usa la UI, la carrera o los tests para asignar skills).
    pub fn from_data_with_profile(
        player: &DataPlayer,
        formation_slot: usize,
        profile: PlayerProfile,
    ) -> Self {
        Self {
            player_id: player.id,
            name: player.name.clone(),
            short_name: player.shirt_name.clone(),
            number: player.number,
            position: player.position,
            attributes: player.attributes,
            profile,
            height_cm: player.height_cm,
            on_pitch: false,
            sent_off: false,
            stamina: (player.condition as f32 / 100.0).clamp(0.2, 1.0),
            pos: Vec2::new(-10.0, -10.0),
            vel: Vec2::ZERO,
            facing: Vec2::X,
            target: Vec2::ZERO,
            role: AiRole::from_position(player.position),
            formation_slot,
            action_cooldown: 0.0,
            tackle_cooldown: 0.0,
            decision_timer: 0.0,
            yellow_cards: 0,
            fouls_since_card: 0,
            minutes_played: 0.0,
            touches: 0,
            sprint: false,
            run_timer: 0.0,
            break_timer: 0.0,
            break_line: 0.0,
            kick_timer: 0.0,
            burst_timer: 0.0,
            jump_timer: 0.0,
            dive_timer: 0.0,
            dive_dir: Vec2::ZERO,
            injury: 0,
            slide_timer: 0.0,
            slide_dir: Vec2::ZERO,
            slide_contact_done: false,
            dribble_phase: 0.0,
            shielding: false,
            close_control_timer: 0.0,
            goals: 0,
            assists: 0,
            shots: 0,
            passes: 0,
            tackles: 0,
            saves: 0,
            has_played: false,
        }
    }

    /// Habilidades del jugador (ver [`crate::skills::PlayerSkills`]).
    pub fn skills(&self) -> PlayerSkills {
        self.profile.skills
    }

    pub fn is_goalkeeper(&self) -> bool {
        self.position.is_goalkeeper()
    }

    /// Extensión del cuerpo (sin brazos) hacia adelante, en metros.
    ///
    /// Es lo que cuenta para el offside (Ley 11): cabeza, torso y piernas sí;
    /// manos y brazos no. La pose agranda la huella legal: una barrida o una
    /// estirada adelantan pies y cuerpo mucho más que el punto central. El
    /// modelo no tiene brazos, así que un brazo extendido nunca agranda esta
    /// huella.
    pub fn body_front(&self) -> f32 {
        if self.slide_timer > 0.0 {
            0.9
        } else if self.dive_timer > 0.0 {
            0.8
        } else {
            0.0
        }
    }

    /// Pose actual: primero las acciones en curso (barrida, estirada, salto,
    /// remate) y después el estado del movimiento.
    pub fn pose(&self) -> PlayerPose {
        if self.slide_timer > 0.0 {
            return PlayerPose::Slide;
        }
        if self.dive_timer > 0.0 {
            return PlayerPose::Dive;
        }
        if self.jump_timer > 0.0 {
            return PlayerPose::Header;
        }
        if self.kick_timer > 0.0 {
            return PlayerPose::Kick;
        }
        let speed = self.vel.length();
        if speed < 0.25 {
            return PlayerPose::Idle;
        }
        let direction = self.vel.normalized_or(self.facing);
        let forward = self.facing.dot(direction);
        if forward < 0.35 {
            return PlayerPose::Turn;
        }
        let target_close = self.target.distance(self.pos) < 1.0;
        if target_close && speed > 1.5 {
            return PlayerPose::Brake;
        }
        if self.sprint {
            PlayerPose::Sprint
        } else if speed > 3.2 {
            PlayerPose::Run
        } else {
            PlayerPose::Jog
        }
    }

    pub fn overall(&self) -> u8 {
        self.attributes.weighted_overall(self.position)
    }

    pub fn max_speed(&self) -> f32 {
        (4.8 + (self.attributes.pace as f32 / 99.0) * 3.6) * self.profile.skills.speed_scale()
    }

    pub fn acceleration(&self) -> f32 {
        let base = 4.5 + (self.attributes.acceleration as f32 / 99.0) * 7.5;
        // El cansancio no sólo baja la velocidad punta: también cuesta arrancar
        // y frenar.
        base * fitness::acceleration_factor(self.stamina)
            * self.profile.skills.acceleration_scale()
    }

    pub fn control_radius(&self) -> f32 {
        0.85 + (self.attributes.ball_control as f32 / 99.0) * 0.55
    }

    /// Puntaje de juego aéreo: altura, físico y definición.
    pub fn header_rating(&self) -> f32 {
        header_rating(self.height_cm, self.attributes.physical, self.attributes.finishing)
            + self.profile.skills.aerial_skill_bonus()
    }

    pub fn effective_speed(&self) -> f32 {
        // Un lesionado leve pierde velocidad; el grave queda casi detenido.
        let injury_factor = match self.injury {
            0 => 1.0,
            1 => 0.82,
            _ => 0.25,
        };
        self.max_speed() * fitness::speed_factor(self.stamina) * injury_factor
    }

    /// Urgencia de rotación por cansancio (0..1): el cansado y poco resistente
    /// es el primero que la IA saca.
    pub fn rotation_urgency(&self) -> f32 {
        fitness::rotation_urgency(self.stamina, self.attributes.stamina)
    }

    /// Factor de error de pase/remate: cansancio más lesión.
    ///
    /// El cansancio agranda el error (ver [`fitness::error_factor`]) y el
    /// lesionado reparte peor todavía: el que juega tocado pierde precisión y
    /// el grave casi no puede golpear el balón.
    pub fn error_factor(&self) -> f32 {
        let injury = match self.injury {
            0 => 1.0,
            1 => 1.18,
            _ => 1.5,
        };
        fitness::error_factor(self.stamina) * injury * self.profile.pes.form_factor()
    }

    pub fn is_injured(&self) -> bool {
        self.injury > 0
    }

    pub fn must_leave(&self) -> bool {
        self.injury >= 2
    }

    /// Calificación del partido (3..10) según aportes y resultado.
    pub fn match_rating(&self, team_won: bool, team_lost: bool) -> f32 {
        let mut rating = 6.0
            + self.goals as f32 * 1.0
            + self.assists as f32 * 0.6
            + (self.saves as f32 * 0.12).min(2.0)
            + self.tackles as f32 * 0.08
            + self.shots as f32 * 0.05
            + self.passes as f32 * 0.01;
        rating -= self.yellow_cards as f32 * 0.4;
        if self.sent_off {
            rating -= 1.5;
        }
        if team_won {
            rating += 0.3;
        } else if team_lost {
            rating -= 0.3;
        }
        rating.clamp(3.0, 10.0)
    }
}

#[derive(Debug, Clone)]
pub struct MatchTeam {
    pub team_id: TeamId,
    pub name: String,
    pub short_name: String,
    pub attacking_dir: f32,
    /// Medidas de la cancha del partido (reglamentaria en 11v11).
    pub pitch: PitchGeometry,
    pub score: u8,
    pub penalty_score: Option<u8>,
    pub subs_used: u8,
    pub max_subs: u8,
    pub bench_size: u8,
    pub tactics: Tactics,
    pub formation: Formation,
    /// Contexto de formación vigente (inicio / con pelota / sin pelota): el
    /// motor lo mantiene al día desde su estado sin balón y [`Self::formation_base`]
    /// elige los puestos de ese contexto. Es un valor por equipo, no por
    /// jugador: no se arma ninguna estructura por cuadro.
    pub formation_context: FormationContext,
    pub players: Vec<MatchPlayer>,
}

impl MatchTeam {
    pub fn on_pitch(&self) -> impl Iterator<Item = (usize, &MatchPlayer)> {
        self.players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off)
    }

    pub fn on_pitch_indices(&self) -> Vec<usize> {
        self.players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off)
            .map(|(i, _)| i)
            .collect()
    }

    pub fn bench_indices(&self) -> Vec<usize> {
        self.players
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.on_pitch && !p.sent_off && !p.has_played)
            .map(|(i, _)| i)
            .collect()
    }

    pub fn goalkeeper_index(&self) -> Option<usize> {
        if let Some(index) = self
            .players
            .iter()
            .enumerate()
            .find(|(_, p)| p.on_pitch && !p.sent_off && p.is_goalkeeper())
            .map(|(i, _)| i)
        {
            return Some(index);
        }
        // Arquero de emergencia: el jugador de campo más cercano al arco propio.
        let goal = self.pitch.goal_center(geometry::defending_goal(self.attacking_dir));
        self.players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off)
            .min_by(|(_, a), (_, b)| {
                a.pos
                    .distance_sq(goal)
                    .partial_cmp(&b.pos.distance_sq(goal))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
    }

    /// Base de formación en metros para un jugador, con el contexto vigente
    /// del equipo ([`Self::formation_context`]).
    pub fn formation_base(&self, player: &MatchPlayer) -> Vec2 {
        self.formation_base_for(player, self.formation_context)
    }

    /// Base de formación en metros para un jugador en un contexto explícito.
    ///
    /// Usa [`Formation::context_slots`]: una variante vacía (o el contexto de
    /// inicio) cae en la alineación base, así que los datos viejos juegan
    /// exactamente como antes.
    pub fn formation_base_for(&self, player: &MatchPlayer, context: FormationContext) -> Vec2 {
        let slots = self.formation.context_slots(context);
        if slots.is_empty() {
            return self.pitch.center();
        }
        let slot = &slots[player.formation_slot.min(slots.len() - 1)];
        let x = if self.attacking_dir > 0.0 {
            slot.x
        } else {
            1.0 - slot.x
        };
        let y = if self.attacking_dir > 0.0 {
            slot.y
        } else {
            1.0 - slot.y
        };
        Vec2::new(x * self.pitch.length, y * self.pitch.width)
    }

    /// Fija el contexto de formación del equipo. El motor lo llama al cambiar de
    /// posesión o al reanudar; también sirve para probar un contexto a mano.
    pub fn set_formation_context(&mut self, context: FormationContext) {
        self.formation_context = context;
    }

    /// Cantidad de arqueros en cancha (posición natural `Gk`).
    pub fn goalkeepers_on_pitch(&self) -> usize {
        self.players
            .iter()
            .filter(|p| p.on_pitch && !p.sent_off && p.is_goalkeeper())
            .count()
    }

    /// Garantiza exactamente un arquero en cancha.
    ///
    /// Las sustituciones y las expulsiones podían dejar dos jugadores con
    /// posición `Gk` a la vez (o ninguno). Si sobra alguno, se queda el de
    /// mejores reflejos y los demás vuelven a su puesto de campo; si no hay
    /// ninguno, el jugador más cercano al arco propio se pone los guantes.
    /// Es idempotente y determinista.
    pub fn normalize_goalkeepers(&mut self) {
        let mut keepers: Vec<usize> = self
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| p.on_pitch && !p.sent_off && p.is_goalkeeper())
            .map(|(i, _)| i)
            .collect();
        match keepers.len() {
            1 => {}
            0 => {
                let own_goal = self.pitch.goal_center(geometry::defending_goal(self.attacking_dir));
                let Some(best) = self
                    .players
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.on_pitch && !p.sent_off)
                    .min_by(|(ia, a), (ib, b)| {
                        let da = a.pos.distance_sq(own_goal);
                        let db = b.pos.distance_sq(own_goal);
                        da.partial_cmp(&db)
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then(ia.cmp(ib))
                    })
                    .map(|(i, _)| i)
                else {
                    return;
                };
                self.players[best].position = Position::Gk;
                self.players[best].role = AiRole::from_position(Position::Gk);
            }
            _ => {
                keepers.sort_by(|a, b| {
                    self.players[*b]
                        .attributes
                        .gk_reflexes
                        .cmp(&self.players[*a].attributes.gk_reflexes)
                        .then(a.cmp(b))
                });
                let keep = keepers[0];
                for index in keepers.into_iter().filter(|i| *i != keep) {
                    // Vuelve al puesto que pide su lugar en la formación; si el
                    // lugar es de arquero, se reubica como defensor central.
                    let slot_position = self
                        .formation
                        .slots
                        .get(self.players[index].formation_slot)
                        .map(|slot| slot.position)
                        .unwrap_or(Position::Cb);
                    let position = if slot_position.is_goalkeeper() {
                        Position::Cb
                    } else {
                        slot_position
                    };
                    self.players[index].position = position;
                    self.players[index].role = AiRole::from_position(position);
                }
            }
        }
    }
}

/// Arma el equipo de partido: 11 titulares según la formación y un banco
/// limitado por las reglas de la competición.
pub fn build_match_team(
    world: &World,
    team_id: TeamId,
    attacking_dir: f32,
    bench_size: u8,
) -> MatchTeam {
    build_match_team_for_format(
        world,
        team_id,
        attacking_dir,
        bench_size,
        MatchFormat::ElevenASide,
    )
}

/// Igual que [`build_match_team`] pero para un formato de partido.
///
/// En fútbol reducido arma `format.per_side()` titulares por lado (arquero
/// incluido) sobre la cancha escalada del formato y con una formación
/// reducida derivada de la táctica del equipo: no fuerza 11 puestos ni rellena
/// con juveniles sintéticos de más. El 11v11 se arma exactamente como siempre.
pub fn build_match_team_for_format(
    world: &World,
    team_id: TeamId,
    attacking_dir: f32,
    bench_size: u8,
    format: MatchFormat,
) -> MatchTeam {
    let per_side = format.per_side();
    let pitch = format.pitch();
    let data_team = world.team(team_id);
    let name = data_team
        .map(|t| t.name.clone())
        .unwrap_or_else(|| format!("Equipo {}", team_id.0));
    let short_name = data_team
        .map(|t| t.short_name.clone())
        .unwrap_or_else(|| name.chars().take(10).collect());
    let tactics = data_team.map(|t| t.tactics.clone()).unwrap_or_default();
    let base_formation = if tactics.formation.slots.len() >= 11 {
        tactics.formation.clone()
    } else {
        Formation::preset("4-3-3").expect("preset válido")
    };
    let formation = reduced_formation(&base_formation, per_side);

    // La convocatoria de una selección puede traer jugadores de otros clubes
    // (o libres); para clubes `match_squad` devuelve el plantel del club.
    let mut squad: Vec<&DataPlayer> = world
        .match_squad(team_id)
        .into_iter()
        .filter_map(|id| world.player(id))
        .collect();
    squad.sort_by(|a, b| b.overall().cmp(&a.overall()).then(a.id.cmp(&b.id)));

    let slots = &formation.slots;
    let mut used = vec![false; squad.len()];
    let mut starters: Vec<usize> = Vec::new();

    for (slot_index, slot) in slots.iter().take(per_side).enumerate() {
        let mut best: Option<(usize, i32)> = None;
        for (i, player) in squad.iter().enumerate() {
            if used[i] {
                continue;
            }
            let mut score = player.overall_at(slot.position) as i32;
            if player.position == slot.position {
                score += 6;
            }
            if slot.position.is_goalkeeper() && player.position.is_goalkeeper() {
                score += 25;
            }
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((i, score));
            }
        }
        if let Some((i, _)) = best {
            used[i] = true;
            starters.push(i);
            let _ = slot_index;
        }
    }

    // Garantizar un arquero en cancha.
    if !starters.iter().any(|i| squad[*i].position.is_goalkeeper()) {
        if let Some((gk, _)) = squad
            .iter()
            .enumerate()
            .find(|(i, p)| !used[*i] && p.position.is_goalkeeper())
        {
            used[gk] = true;
            if starters.len() >= per_side {
                let replaced = starters.pop().unwrap();
                used[replaced] = false;
            }
            starters.push(gk);
        }
    }

    let mut players: Vec<MatchPlayer> = Vec::new();
    for (slot_index, squad_index) in starters.iter().enumerate() {
        let mut mp = MatchPlayer::from_data(squad[*squad_index], slot_index);
        let slot = &slots[slot_index.min(slots.len() - 1)];
        let mut pos = Vec2::new(slot.x * pitch.length, slot.y * pitch.width);
        if attacking_dir < 0.0 {
            pos = pitch.mirror(pos);
        }
        mp.pos = pos;
        mp.target = pos;
        mp.on_pitch = true;
        mp.facing = if attacking_dir > 0.0 { Vec2::X } else { -Vec2::X };
        players.push(mp);
    }

    // Completar con juveniles sintéticos si el plantel no alcanza para el
    // formato (11 en un partido reglamentario, N en uno reducido).
    let average = if squad.is_empty() {
        world.team(team_id).map(|t| t.reputation).unwrap_or(55)
    } else {
        (squad.iter().map(|p| p.overall() as u32).sum::<u32>() / squad.len() as u32) as u8
    }
    .clamp(45, 75);
    let mut next_number = players.iter().map(|p| p.number).max().unwrap_or(0) + 1;
    while players.len() < per_side {
        let slot_index = players.len();
        let position = slots
            .get(slot_index)
            .map(|slot| slot.position)
            .unwrap_or(Position::Cmf);
        let number = next_number.min(99);
        next_number += 1;
        let data = synthetic_player_data(team_id, position, number, average);
        let mut mp = MatchPlayer::from_data(&data, slot_index);
        mp.on_pitch = true;
        let slot = &slots[slot_index.min(slots.len() - 1)];
        let mut pos = Vec2::new(slot.x * pitch.length, slot.y * pitch.width);
        if attacking_dir < 0.0 {
            pos = pitch.mirror(pos);
        }
        mp.pos = pos;
        mp.target = pos;
        mp.facing = if attacking_dir > 0.0 { Vec2::X } else { -Vec2::X };
        players.push(mp);
    }

    // Banco.
    let starters_count = starters.len();
    let mut bench_taken = 0u8;
    for (i, player) in squad.iter().enumerate() {
        if used[i] {
            continue;
        }
        if bench_taken >= bench_size {
            break;
        }
        let mut mp = MatchPlayer::from_data(player, 0);
        mp.pos = Vec2::new(-10.0 - bench_taken as f32, -10.0);
        mp.target = mp.pos;
        players.push(mp);
        bench_taken += 1;
    }

    let _ = starters_count;

    let mut team = MatchTeam {
        team_id,
        name,
        short_name,
        attacking_dir,
        pitch,
        score: 0,
        penalty_score: None,
        subs_used: 0,
        max_subs: 0,
        bench_size,
        tactics,
        formation,
        formation_context: FormationContext::Kickoff,
        players,
    };
    // Un equipo sale a la cancha con exactamente un arquero, aunque la
    // formación traiga más de un puesto de arquero o el plantel sea raro.
    team.normalize_goalkeepers();
    team
}

/// Reduce una formación de 11 puestos a `per_side` (arquero incluido).
///
/// Conserva un arquero y reparte los puestos de campo de la formación original
/// en orden de avance, tomando una muestra uniforme: el 4v4 de un 4-3-3 queda
/// con arquero, un defensor, un volante y un delantero. Los puestos se acotan
/// lejos de las líneas para que el equipo reducido no arranque pegado a la
/// banda. Con `per_side >= 11` devuelve la formación original sin tocarla.
///
/// Las variantes de contexto ("con pelota" / "sin pelota") se recortan con la
/// misma regla: si el equipo las tiene editadas, el reducido las conserva en vez
/// de jugar siempre la base. Sin variantes los contextos quedan vacíos, como
/// antes.
fn reduced_formation(base: &Formation, per_side: usize) -> Formation {
    if per_side >= 11 {
        return base.clone();
    }
    let mut reduced = Formation {
        name: format!("{per_side}v{per_side}"),
        slots: reduced_slots(&base.slots, per_side),
        contexts: FormationContexts::default(),
    };
    // `FormationContexts::get` devuelve `None` para inicio y para variantes
    // vacías, así que sólo se copian los contextos con override propio.
    for context in FormationContext::ALL {
        if let Some(variant) = base.contexts.get(context) {
            reduced
                .contexts
                .set(context, reduced_slots(variant, per_side));
        }
    }
    reduced
}

/// Núcleo de [`reduced_formation`]: recorta una alineación a `per_side`
/// puestos (arquero incluido), con el arquero fijo en su lugar.
fn reduced_slots(slots: &[FormationSlot], per_side: usize) -> Vec<FormationSlot> {
    let mut reduced = Vec::with_capacity(per_side);
    let keeper = slots
        .iter()
        .find(|slot| slot.position.is_goalkeeper())
        .cloned()
        .unwrap_or(FormationSlot {
            position: Position::Gk,
            x: 0.04,
            y: 0.5,
        });
    reduced.push(FormationSlot {
        position: keeper.position,
        x: 0.04,
        y: 0.5,
    });
    let mut outfield: Vec<FormationSlot> = slots
        .iter()
        .filter(|slot| !slot.position.is_goalkeeper())
        .cloned()
        .collect();
    outfield.sort_by(|a, b| {
        a.x.partial_cmp(&b.x)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
    });
    if outfield.is_empty() {
        outfield = Formation::preset("4-3-3")
            .expect("preset válido")
            .slots
            .into_iter()
            .filter(|slot| !slot.position.is_goalkeeper())
            .collect();
    }
    let needed = per_side.saturating_sub(1);
    for i in 0..needed {
        let index = if needed <= 1 {
            outfield.len() / 2
        } else {
            i * (outfield.len() - 1) / (needed - 1)
        };
        let source = outfield[index.min(outfield.len() - 1)].clone();
        reduced.push(FormationSlot {
            position: source.position,
            x: source.x.clamp(0.12, 0.88),
            y: source.y.clamp(0.10, 0.90),
        });
    }
    reduced
}

/// Jugador de relleno para equipos con plantel incompleto.
fn synthetic_player_data(team: TeamId, position: Position, number: u8, overall: u8) -> DataPlayer {
    let mut attributes = Attributes::default();
    attributes.adjust(overall as i32 - attributes.weighted_overall(position) as i32);
    DataPlayer {
        id: PlayerId(900_000 + number as u32),
        name: format!("Canterano {number}"),
        shirt_name: format!("CANTERA {number}"),
        number,
        position,
        secondary_positions: Vec::new(),
        age: 19,
        nationality: "Local".into(),
        foot: rb_data::Foot::Right,
        height_cm: 180,
        weight_kg: 75,
        attributes,
        team: Some(team),
        condition: 100,
        form: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lineup_has_eleven_and_bench() {
        let world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let team = build_match_team(&world, team_id, 1.0, 7);
        assert_eq!(team.on_pitch_indices().len(), 11);
        assert!(team.bench_indices().len() <= 7);
        assert!(team.goalkeeper_index().is_some());
        // Todos los titulares están dentro de la cancha.
        for i in team.on_pitch_indices() {
            let p = &team.players[i];
            assert!(p.pos.x >= 0.0 && p.pos.x <= geometry::PITCH_LENGTH);
            assert!(p.pos.y >= 0.0 && p.pos.y <= geometry::PITCH_WIDTH);
        }
    }

    #[test]
    fn formation_base_follows_the_context() {
        let world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let mut team = build_match_team(&world, team_id, 1.0, 7);
        let index = team
            .on_pitch_indices()
            .into_iter()
            .find(|i| team.players[*i].formation_slot == 10)
            .expect("titular en el puesto 10");
        let player = team.players[index].clone();
        let base = team.formation_base(&player);
        // Sin variantes guardadas, los tres contextos usan la base.
        for context in FormationContext::ALL {
            assert_eq!(
                team.formation_base_for(&player, context),
                base,
                "{context:?} debería caer en la base"
            );
        }
        // Con variantes distintas, la alineación cambia según el contexto.
        let mut with_ball = team.formation.slots.clone();
        with_ball[10].x = (with_ball[10].x - 0.3).clamp(0.05, 0.95);
        with_ball[10].y = (with_ball[10].y + 0.15).clamp(0.05, 0.95);
        let mut without_ball = team.formation.slots.clone();
        without_ball[10].x = (without_ball[10].x + 0.15).clamp(0.05, 0.95);
        assert!(team
            .formation
            .set_context_slots(FormationContext::WithBall, with_ball));
        assert!(team
            .formation
            .set_context_slots(FormationContext::WithoutBall, without_ball));
        let attacking = team.formation_base_for(&player, FormationContext::WithBall);
        let defending = team.formation_base_for(&player, FormationContext::WithoutBall);
        assert!(
            attacking.distance(defending) > 5.0,
            "con pelota {attacking:?} vs sin pelota {defending:?}"
        );
        // `formation_base` usa el contexto vigente que fija el motor.
        team.set_formation_context(FormationContext::WithBall);
        assert_eq!(team.formation_base(&player), attacking);
        team.set_formation_context(FormationContext::WithoutBall);
        assert_eq!(team.formation_base(&player), defending);
        team.set_formation_context(FormationContext::Kickoff);
        assert_eq!(team.formation_base(&player), base);
    }

    #[test]
    fn reduced_formation_keeps_context_overrides() {
        let mut base = Formation::preset("4-3-3").expect("4-3-3");
        // Sin variantes el resultado queda como siempre: contextos vacíos.
        assert!(reduced_formation(&base, 4).contexts.is_empty());
        // Una variante "con pelota" propia se recorta con la misma regla.
        let with_ball: Vec<FormationSlot> = base
            .slots
            .iter()
            .map(|slot| FormationSlot {
                position: slot.position,
                x: if slot.position.is_goalkeeper() {
                    slot.x
                } else {
                    (slot.x + 0.1).min(0.95)
                },
                y: slot.y,
            })
            .collect();
        assert!(base.set_context_slots(FormationContext::WithBall, with_ball));
        let reduced = reduced_formation(&base, 4);
        assert_eq!(reduced.slots.len(), 4);
        let with_ball = reduced.context_slots(FormationContext::WithBall);
        assert_eq!(with_ball.len(), 4);
        // El arquero se fuerza igual que en la base.
        assert!(with_ball[0].position.is_goalkeeper());
        assert_eq!(with_ball[0].x, 0.04);
        assert_eq!(with_ball[0].y, 0.5);
        assert_ne!(with_ball, reduced.slots.as_slice());
        assert!(!reduced.has_context_override(FormationContext::WithoutBall));
        // El 11v11 no toca nada.
        assert_eq!(reduced_formation(&base, 11), base);
    }

    #[test]
    fn mirrored_team_starts_on_other_half() {
        let world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let home = build_match_team(&world, team_id, 1.0, 7);
        let away = build_match_team(&world, team_id, -1.0, 7);
        let home_gk = &home.players[home.goalkeeper_index().unwrap()];
        let away_gk = &away.players[away.goalkeeper_index().unwrap()];
        assert!(home_gk.pos.x < geometry::CENTER.x);
        assert!(away_gk.pos.x > geometry::CENTER.x);
    }

    #[test]
    fn attributes_drive_speed() {
        let world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let team = build_match_team(&world, team_id, 1.0, 7);
        for p in &team.players {
            assert!(p.max_speed() >= 4.8 && p.max_speed() <= 8.4);
            assert!(p.acceleration() > 0.0);
        }
    }

    #[test]
    fn a_lineup_always_has_exactly_one_goalkeeper() {
        let world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let team = build_match_team(&world, team_id, 1.0, 7);
        assert_eq!(team.goalkeepers_on_pitch(), 1);
        assert!(team.goalkeeper_index().is_some());
    }

    #[test]
    fn a_formation_with_two_keeper_slots_still_fields_one() {
        let mut world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let formation = &mut world.teams.get_mut(&team_id).unwrap().tactics.formation;
        formation.slots[1].position = Position::Gk;
        formation.slots[2].position = Position::Gk;
        let team = build_match_team(&world, team_id, 1.0, 7);
        assert_eq!(team.goalkeepers_on_pitch(), 1);
        assert_eq!(team.on_pitch_indices().len(), 11);
    }

    #[test]
    fn extra_keepers_are_converted_to_outfield_players() {
        let world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let mut team = build_match_team(&world, team_id, 1.0, 7);
        // Dos arqueros en cancha: el peor de reflejos pierde los guantes.
        let second = team
            .on_pitch_indices()
            .into_iter()
            .find(|i| !team.players[*i].is_goalkeeper())
            .unwrap();
        team.players[second].position = Position::Gk;
        team.normalize_goalkeepers();
        assert_eq!(team.goalkeepers_on_pitch(), 1);
        assert!(!team.players[second].is_goalkeeper());
        assert_eq!(team.players[second].role, AiRole::from_position(team.players[second].position));
    }

    #[test]
    fn no_keeper_promotes_the_closest_player_to_the_goal() {
        let world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let mut team = build_match_team(&world, team_id, 1.0, 7);
        let keeper = team.goalkeeper_index().unwrap();
        team.players[keeper].position = Position::Cb;
        team.players[keeper].role = AiRole::from_position(Position::Cb);
        assert_eq!(team.goalkeepers_on_pitch(), 0);
        team.normalize_goalkeepers();
        assert_eq!(team.goalkeepers_on_pitch(), 1);
        assert!(team.goalkeeper_index().is_some());
    }

    #[test]
    fn short_squads_are_filled_to_eleven() {
        let mut world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let squad: Vec<_> = world.players_of(team_id).iter().map(|p| p.id).collect();
        for id in squad.iter().skip(3) {
            world.remove_player(*id);
        }
        let team = build_match_team(&world, team_id, 1.0, 7);
        assert_eq!(team.on_pitch_indices().len(), 11);
        let numbers: std::collections::BTreeSet<u8> = team
            .on_pitch_indices()
            .into_iter()
            .map(|i| team.players[i].number)
            .collect();
        assert_eq!(numbers.len(), 11, "dorsales únicos");
    }

    #[test]
    fn empty_squad_still_fields_eleven() {
        let mut world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let squad: Vec<_> = world.players_of(team_id).iter().map(|p| p.id).collect();
        for id in squad {
            world.remove_player(id);
        }
        let team = build_match_team(&world, team_id, -1.0, 7);
        assert_eq!(team.on_pitch_indices().len(), 11);
    }

    #[test]
    fn emergency_goalkeeper_when_the_keeper_leaves() {
        let world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let mut team = build_match_team(&world, team_id, 1.0, 7);
        let gk = team.goalkeeper_index().unwrap();
        team.players[gk].on_pitch = false;
        let emergency = team.goalkeeper_index().expect("debe haber un reemplazo");
        assert_ne!(emergency, gk);
        assert!(team.players[emergency].on_pitch);
    }

    #[test]
    fn pose_follows_movement_and_actions() {
        let world = World::sample();
        let team_id = *world.teams.keys().next().unwrap();
        let mut team = build_match_team(&world, team_id, 1.0, 7);
        let p = &mut team.players[0];
        p.vel = Vec2::ZERO;
        p.facing = Vec2::X;
        p.target = p.pos;
        assert_eq!(p.pose(), PlayerPose::Idle);
        // Corriendo hacia donde mira.
        p.vel = Vec2::new(5.0, 0.0);
        p.target = p.pos + Vec2::new(20.0, 0.0);
        assert_eq!(p.pose(), PlayerPose::Run);
        p.sprint = true;
        assert_eq!(p.pose(), PlayerPose::Sprint);
        // Llega al objetivo pero todavía lleva velocidad: frena.
        p.target = p.pos;
        assert_eq!(p.pose(), PlayerPose::Brake);
        // Inercia en contra de la mirada: gira.
        p.vel = Vec2::new(-5.0, 0.0);
        assert_eq!(p.pose(), PlayerPose::Turn);
        // Acciones puntuales mandan sobre el movimiento.
        p.kick_timer = 0.2;
        assert_eq!(p.pose(), PlayerPose::Kick);
        p.kick_timer = 0.0;
        p.jump_timer = 0.2;
        assert_eq!(p.pose(), PlayerPose::Header);
        p.jump_timer = 0.0;
        p.slide_timer = 0.3;
        assert_eq!(p.pose(), PlayerPose::Slide);
    }

    #[test]
    fn match_player_reads_skills_from_the_profile() {
        use crate::skills::{PlayerProfile, PlayerSkill, PlayerSkills};
        let world = World::sample();
        let data = world.players.values().next().unwrap();
        // `rb-data` no expone habilidades todavía: sin perfil no hay efecto.
        let plain = MatchPlayer::from_data(data, 0);
        assert!(plain.skills().is_empty());
        assert_eq!(plain.profile, PlayerProfile::default());
        // Con perfil explícito las habilidades llegan al jugador de partido.
        let skills = PlayerSkills::from_codes(["sprint_speed", "heading"]);
        let profiled = MatchPlayer::from_data_with_profile(data, 0, PlayerProfile::new(skills));
        assert!(profiled.skills().has(PlayerSkill::SprintSpeed));
        assert!(profiled.skills().has(PlayerSkill::Heading));
        assert_eq!(profiled.skills().len(), 2);
    }

    #[test]
    fn skills_scale_speed_acceleration_and_headers() {
        use crate::skills::{PlayerProfile, PlayerSkills};
        let world = World::sample();
        let data = world.players.values().next().unwrap();
        let plain = MatchPlayer::from_data(data, 0);
        let mut skills = PlayerSkills::empty();
        skills.insert(crate::skills::PlayerSkill::SprintSpeed);
        skills.insert(crate::skills::PlayerSkill::Heading);
        let boosted = MatchPlayer::from_data_with_profile(data, 0, PlayerProfile::new(skills));
        assert!(boosted.max_speed() > plain.max_speed());
        assert!(boosted.acceleration() > plain.acceleration());
        assert!(boosted.header_rating() > plain.header_rating());
        // El perfil neutro deja todo exactamente igual.
        assert_eq!(plain.max_speed(), MatchPlayer::from_data(data, 0).max_speed());
    }

    #[test]
    fn pes_form_scales_the_error_factor() {
        use crate::skills::{PlayerProfile, PesAttributes};
        let world = World::sample();
        let data = world.players.values().next().unwrap();
        let plain = MatchPlayer::from_data(data, 0);
        let in_form_profile = PlayerProfile::with_pes(
            crate::skills::PlayerSkills::empty(),
            PesAttributes {
                form: 8,
                ..PesAttributes::default()
            },
        );
        let in_form = MatchPlayer::from_data_with_profile(data, 0, in_form_profile);
        let out_of_form_profile = PlayerProfile::with_pes(
            crate::skills::PlayerSkills::empty(),
            PesAttributes {
                form: 1,
                ..PesAttributes::default()
            },
        );
        let out_of_form = MatchPlayer::from_data_with_profile(data, 0, out_of_form_profile);
        assert!(in_form.error_factor() < plain.error_factor());
        assert!(out_of_form.error_factor() > plain.error_factor());
    }

    #[test]
    fn match_team_uses_national_callups() {
        use rb_data::international::{is_national_team, national_teams};

        let mut world = World::sample();
        let selection = national_teams(&world)
            .into_iter()
            .find(|national| national.country.name == "Argentina")
            .expect("el mundo de ejemplo tiene Argentina")
            .team;
        let club = world
            .teams
            .values()
            .map(|team| team.id)
            .find(|id| !is_national_team(&world, *id))
            .unwrap();
        // 11 jugadores de club convocados: si `build_match_team` ignorara la
        // convocatoria usaría el plantel propio de la selección y este test
        // fallaría.
        let picks: Vec<PlayerId> = world
            .players_of(club)
            .iter()
            .take(11)
            .map(|player| player.id)
            .collect();
        for player in &picks {
            world.call_up(selection, *player).unwrap();
        }

        let team = build_match_team(&world, selection, 1.0, 7);
        let called: std::collections::BTreeSet<PlayerId> = picks.iter().copied().collect();
        assert_eq!(team.on_pitch_indices().len(), 11);
        for player in &team.players {
            assert!(
                called.contains(&player.player_id),
                "jugador no convocado en la selección: {}",
                player.name
            );
        }
    }
}
