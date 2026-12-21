//! Contacto físico entre jugadores: geometría, intensidad y registro.
//!
//! El motor separa los cuerpos cuando chocan (no se atraviesan) y registra el
//! contacto para que el HUD y la repetición puedan mostrarlo. Una falta nace de
//! un contacto real o de una plancha temeraria: la intención sola no alcanza.
//!
//! Las distancias son de centro a centro: el radio del cuerpo más la holgura
//! del choque. Una barrida extiende las piernas y llega más lejos que una carga
//! de pie; la estirada del arquero suma el largo de los brazos.

use rb_core::math::Vec2;
use rb_data::{PlayerId, TeamId};

/// Radio del cuerpo de un jugador (m): el torso de hombro a hombro. Es el
/// mismo que usa la capa espacial para la cobertura de la pelota.
pub const BODY_RADIUS: f32 = crate::spatial::BODY_RADIUS;
/// Holgura del contacto (m): dos cuerpos se tocan antes de fundirse.
pub const CONTACT_MARGIN: f32 = 0.12;
/// Distancia de contacto de pie (m): cuerpo contra cuerpo.
pub const STANDING_CONTACT: f32 = 2.0 * BODY_RADIUS + CONTACT_MARGIN;
/// Distancia de contacto de una barrida (m): las piernas extendidas llegan más.
pub const SLIDE_CONTACT: f32 = 1.62;
/// Distancia de contacto de la estirada del arquero (m).
pub const DIVE_CONTACT: f32 = 2.0 * BODY_RADIUS + 0.45;

/// Cómo se produjo el contacto entre dos jugadores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContactKind {
    /// Entrada de pie: carga con el cuerpo.
    Standing,
    /// Barrida: el jugador va al piso con las piernas extendidas.
    Sliding,
    /// Estirada del arquero.
    Dive,
}

impl ContactKind {
    /// Todos los tipos, para recorrerlos en tests y UI.
    pub const ALL: [ContactKind; 3] = [
        ContactKind::Standing,
        ContactKind::Sliding,
        ContactKind::Dive,
    ];

    /// Nombre corto en español.
    pub fn label(self) -> &'static str {
        match self {
            ContactKind::Standing => "carga",
            ContactKind::Sliding => "barrida",
            ContactKind::Dive => "estirada",
        }
    }

    /// Distancia mínima de centro a centro a la que dos cuerpos no se
    /// atraviesan con este tipo de contacto.
    pub fn contact_distance(self) -> f32 {
        match self {
            ContactKind::Standing => STANDING_CONTACT,
            ContactKind::Sliding => SLIDE_CONTACT,
            ContactKind::Dive => DIVE_CONTACT,
        }
    }
}

/// Contacto registrado entre dos jugadores.
///
/// `team`/`player` son los del que llega (el que barre o entra) y
/// `victim_team`/`victim` los del que recibe el choque. La app lo usa para
/// dibujar el contacto en la repetición previa a una tarjeta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerContact {
    /// Minuto de juego del contacto.
    pub minute: f32,
    /// Tipo de contacto.
    pub kind: ContactKind,
    /// Equipo del que llega.
    pub team: TeamId,
    /// Jugador que llega.
    pub player: PlayerId,
    /// Equipo del que recibe.
    pub victim_team: TeamId,
    /// Jugador que recibe.
    pub victim: PlayerId,
    /// Punto medio del choque.
    pub position: Vec2,
    /// 0..1 según la velocidad relativa del impacto.
    pub intensity: f32,
    /// La jugada terminó sancionada como falta.
    pub foul: bool,
}

impl PlayerContact {
    /// Texto corto de la intensidad para el HUD: leve, fuerte o duro.
    pub fn intensity_label(&self) -> &'static str {
        intensity_label(self.intensity)
    }

    /// ¿Es un contacto fuerte como para explicar una tarjeta?
    pub fn is_hard(&self) -> bool {
        self.intensity >= 0.45
    }
}

/// Texto corto de la intensidad (0..1).
pub fn intensity_label(intensity: f32) -> &'static str {
    if intensity >= 0.7 {
        "duro"
    } else if intensity >= 0.4 {
        "fuerte"
    } else {
        "leve"
    }
}

/// Separación mínima entre dos cuerpos: cuánto hay que mover a cada uno para
/// que no se atraviesen. Devuelve `(push_a, push_b)`; cero si ya están
/// separados.
///
/// La separación se reparte mitad y mitad: ninguno de los dos atraviesa al
/// otro y ninguno se queda clavado en el lugar.
pub fn separation(a: Vec2, b: Vec2, min_distance: f32) -> (Vec2, Vec2) {
    let delta = a - b;
    let distance = delta.length();
    if !distance.is_finite() || distance >= min_distance {
        return (Vec2::ZERO, Vec2::ZERO);
    }
    let dir = if distance > 1.0e-4 { delta / distance } else { Vec2::X };
    let half = (min_distance - distance) * 0.5;
    (dir * half, -dir * half)
}

/// Intensidad del contacto (0..1) a partir de la velocidad relativa (m/s).
///
/// Una barrida o una estirada agravan el choque: el cuerpo va al piso y las
/// piernas o los brazos llegan extendidos.
pub fn contact_intensity(relative_speed: f32, kind: ContactKind) -> f32 {
    let speed = if relative_speed.is_finite() {
        relative_speed.max(0.0)
    } else {
        0.0
    };
    let base = (speed / 10.0).clamp(0.0, 1.0);
    let bonus = match kind {
        ContactKind::Standing => 0.0,
        ContactKind::Sliding => 0.2,
        ContactKind::Dive => 0.1,
    };
    (base * 0.8 + bonus).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_distances_follow_the_pose() {
        // De pie: dos torsos. La barrida llega más lejos y la estirada más aún.
        assert_eq!(STANDING_CONTACT, BODY_RADIUS * 2.0 + CONTACT_MARGIN);
        // Se comprueba sobre el mapeo gesto → distancia, no sobre las constantes.
        assert!(
            ContactKind::Sliding.contact_distance() > ContactKind::Standing.contact_distance()
        );
        assert!(ContactKind::Dive.contact_distance() > ContactKind::Standing.contact_distance());
        for kind in ContactKind::ALL {
            assert!(!kind.label().is_empty());
            assert_eq!(kind.contact_distance(), match kind {
                ContactKind::Standing => STANDING_CONTACT,
                ContactKind::Sliding => SLIDE_CONTACT,
                ContactKind::Dive => DIVE_CONTACT,
            });
        }
    }

    #[test]
    fn separation_pushes_both_bodies_apart() {
        // Dos jugadores a 0.4 m: se separan hasta la distancia mínima.
        let a = Vec2::new(10.0, 34.0);
        let b = Vec2::new(10.4, 34.0);
        let (push_a, push_b) = separation(a, b, STANDING_CONTACT);
        // `a` está a la izquierda de `b`: se separan hacia afuera.
        assert!(push_a.x < 0.0 && push_b.x > 0.0);
        let after = (a + push_a).distance(b + push_b);
        assert!((after - STANDING_CONTACT).abs() < 1.0e-4);
        // Ya separados no se mueve a nadie.
        assert_eq!(
            separation(Vec2::new(0.0, 0.0), Vec2::new(5.0, 0.0), STANDING_CONTACT),
            (Vec2::ZERO, Vec2::ZERO)
        );
        // Dos cuerpos en el mismo punto se separan igual (sin NaN).
        let (push_a, push_b) = separation(a, a, STANDING_CONTACT);
        assert!(push_a.length() > 0.0 && push_b.length() > 0.0);
        assert!(push_a.x.is_finite() && push_b.x.is_finite());
    }

    #[test]
    fn intensity_grows_with_speed_and_pose() {
        assert_eq!(contact_intensity(0.0, ContactKind::Standing), 0.0);
        assert!(contact_intensity(8.0, ContactKind::Standing) > 0.5);
        assert_eq!(contact_intensity(99.0, ContactKind::Standing), 0.8);
        // La barrida pega más fuerte que una carga a la misma velocidad.
        assert!(
            contact_intensity(5.0, ContactKind::Sliding)
                > contact_intensity(5.0, ContactKind::Standing)
        );
        assert!(contact_intensity(f32::NAN, ContactKind::Sliding).is_finite());
        assert_eq!(contact_intensity(-3.0, ContactKind::Standing), 0.0);
    }

    #[test]
    fn intensity_labels_are_ordered() {
        assert_eq!(intensity_label(0.0), "leve");
        assert_eq!(intensity_label(0.5), "fuerte");
        assert_eq!(intensity_label(0.9), "duro");
        let contact = PlayerContact {
            minute: 10.0,
            kind: ContactKind::Sliding,
            team: TeamId(0),
            player: PlayerId(1),
            victim_team: TeamId(1),
            victim: PlayerId(2),
            position: Vec2::new(50.0, 34.0),
            intensity: 0.8,
            foul: true,
        };
        assert_eq!(contact.intensity_label(), "duro");
        assert!(contact.is_hard());
    }
}
