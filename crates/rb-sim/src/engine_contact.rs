//! Contactos entre jugadores: choque de las barridas, separación de cuerpos y
//! registro para el HUD y la repetición.
//!
//! Es un submódulo de [`crate::engine`] para compartir los campos privados del
//! motor sin abrir la API pública del crate.

use rb_core::math::Vec2;

use crate::ball::PlayerRef;
use crate::contact::{self, ContactKind, PlayerContact};
use crate::events::MatchEventKind;
use crate::geometry;

use super::MatchEngine;

/// Segundos dentro de los que un segundo choque del mismo par es el mismo
/// contacto sostenido: no se vuelve a registrar.
const CONTACT_REPEAT_SECONDS: f32 = 0.5;

impl MatchEngine {
    /// Arranca una barrida: duración, dirección y reinicio del contacto.
    ///
    /// Es el único punto de arranque (humano y IA) para que la métrica de
    /// barridas ejecutadas cuente lo que de verdad pasó en la cancha.
    pub(super) fn start_slide(&mut self, team: usize, index: usize, direction: Vec2, seconds: f32) {
        let p = &mut self.teams[team].players[index];
        if p.slide_timer > 0.0 {
            return;
        }
        p.slide_timer = seconds.max(0.0);
        p.slide_dir = direction.normalized_or_zero();
        p.slide_contact_done = false;
        self.stats.slide_attempts[team] += 1;
    }

    /// Registra un contacto entre dos jugadores, los separa (no se atraviesan)
    /// y lo expone como evento para la repetición. Devuelve `true` si el
    /// contacto quedó registrado (un choque sostenido no se duplica).
    pub(super) fn register_player_contact(
        &mut self,
        team: usize,
        player: usize,
        victim_team: usize,
        victim: usize,
        kind: ContactKind,
    ) -> bool {
        let a_pos = self.teams[team].players[player].pos;
        let b_pos = self.teams[victim_team].players[victim].pos;
        // Separación: cada cuerpo se corre la mitad de lo que se superponían.
        let (push_a, push_b) = contact::separation(a_pos, b_pos, kind.contact_distance());
        self.teams[team].players[player].pos = geometry::clamp_to_pitch(a_pos + push_a);
        self.teams[victim_team].players[victim].pos = geometry::clamp_to_pitch(b_pos + push_b);
        if kind == ContactKind::Sliding {
            self.teams[team].players[player].slide_contact_done = true;
        }
        // Impulso del choque: el rival se frena y queda un instante sin acción.
        let dir = (b_pos - a_pos).normalized_or(self.teams[team].players[player].facing);
        let relative = (self.teams[team].players[player].vel
            - self.teams[victim_team].players[victim].vel)
            .length();
        let intensity = contact::contact_intensity(relative, kind);
        {
            let v = &mut self.teams[victim_team].players[victim];
            v.vel += dir * (0.5 + intensity * 1.5);
            v.action_cooldown = v.action_cooldown.max(0.25);
        }
        // Un choque sostenido no llena el registro: mismo par en el mismo instante.
        let player_id = self.teams[team].players[player].player_id;
        let victim_id = self.teams[victim_team].players[victim].player_id;
        let minute = self.minute();
        let repeated = self.contacts.iter().rev().take(8).any(|c| {
            c.player == player_id
                && c.victim == victim_id
                && (minute - c.minute) * 60.0 < CONTACT_REPEAT_SECONDS
        });
        if repeated {
            return false;
        }
        let record = PlayerContact {
            minute,
            kind,
            team: self.team_id(team),
            player: player_id,
            victim_team: self.team_id(victim_team),
            victim: victim_id,
            position: (a_pos + b_pos) * 0.5,
            intensity,
            foul: false,
        };
        self.contacts.push(record);
        self.stats.contacts[team] += 1;
        if kind == ContactKind::Sliding {
            self.stats.slide_contacts[team] += 1;
        }
        self.event(MatchEventKind::PlayerContact {
            team: record.team,
            player: record.player,
            victim_team: record.victim_team,
            victim: record.victim,
            intensity,
            sliding: kind == ContactKind::Sliding,
        });
        true
    }

    /// Marca como falta el último contacto entre estos dos jugadores (el que
    /// después explica la tarjeta en la repetición). Devuelve si había uno.
    pub(super) fn mark_contact_foul(
        &mut self,
        team: usize,
        player: usize,
        victim_team: usize,
        victim: usize,
    ) -> bool {
        let player_id = self.teams[team].players[player].player_id;
        let victim_id = self.teams[victim_team].players[victim].player_id;
        if let Some(contact) = self
            .contacts
            .iter_mut()
            .rev()
            .find(|c| c.player == player_id && c.victim == victim_id)
        {
            contact.foul = true;
            return true;
        }
        false
    }

    /// Resuelve el choque de las barridas en curso contra el cuerpo más cercano.
    ///
    /// La barrida se ejecuta de verdad: avanza en el piso y, si alcanza a un
    /// rival, lo toca (se separan los cuerpos, se registra el contacto) y, si
    /// ese rival lleva el balón, se resuelve el desafío como un quite.
    pub(super) fn resolve_slide_body_contacts(&mut self) {
        let mut sliders: Vec<(usize, usize)> = Vec::new();
        for t in 0..2 {
            for (i, p) in self.teams[t].players.iter().enumerate() {
                if p.on_pitch && !p.sent_off && p.slide_timer > 0.0 && !p.slide_contact_done {
                    sliders.push((t, i));
                }
            }
        }
        for (t, i) in sliders {
            let slide_pos = self.teams[t].players[i].pos;
            let carrier = self.ball.owner.filter(|owner| owner.team != t);
            // El portador tiene prioridad: es el que puede sufrir la falta.
            let mut target = carrier
                .map(|owner| {
                    let distance =
                        slide_pos.distance(self.teams[owner.team].players[owner.player].pos);
                    (owner.team, owner.player, distance, true)
                })
                .filter(|(_, _, distance, _)| *distance <= contact::SLIDE_CONTACT);
            if target.is_none() {
                for other in 0..2 {
                    if other == t {
                        continue;
                    }
                    for (j, rival) in self.teams[other].players.iter().enumerate() {
                        if !rival.on_pitch || rival.sent_off {
                            continue;
                        }
                        let distance = slide_pos.distance(rival.pos);
                        if distance > contact::SLIDE_CONTACT {
                            continue;
                        }
                        if target
                            .map(|(_, _, best, _)| distance < best)
                            .unwrap_or(true)
                        {
                            target = Some((other, j, distance, false));
                        }
                    }
                }
            }
            let Some((other, rival, _, is_carrier)) = target else {
                continue;
            };
            if is_carrier {
                // Desafío real: la lógica del quite decide si gana el balón o
                // comete falta, sin que el enfriamiento de un intento previo
                // lo bloquee.
                self.teams[t].players[i].tackle_cooldown = 0.0;
                self.try_tackle_committed(
                    t,
                    i,
                    PlayerRef {
                        team: other,
                        player: rival,
                    },
                    true,
                );
            }
            if !self.teams[t].players[i].slide_contact_done {
                self.register_player_contact(t, i, other, rival, ContactKind::Sliding);
            }
        }
    }

    /// Contactos registrados en el partido, en orden.
    pub fn contacts(&self) -> &[PlayerContact] {
        &self.contacts
    }

    /// Último contacto registrado.
    pub fn last_contact(&self) -> Option<PlayerContact> {
        self.contacts.last().copied()
    }

    /// Contactos en una ventana alrededor de `minute` (en minutos): la
    /// repetición de una tarjeta muestra los cuerpos que chocaron antes.
    pub fn contacts_near(&self, minute: f32, window: f32) -> Vec<PlayerContact> {
        let window = window.max(0.0);
        self.contacts
            .iter()
            .copied()
            .filter(|c| (c.minute - minute).abs() <= window)
            .collect()
    }
}
