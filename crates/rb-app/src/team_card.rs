//! Zonas interactivas de la tarjeta de equipo del amistoso.
//!
//! La tarjeta no es un solo botón: la franja de arriba (escudo, nombre, país,
//! liga, OVR y estrellas) cambia el equipo elegido, mientras que la cancha con
//! la alineación y el botón ONCE INICIAL abren el editor de once inicial. Este
//! módulo es la geometría pura de esas zonas: el dibujo y el hit-test del mouse
//! usan los mismos rectángulos, y se puede probar sin abrir ventana.

use rb_ui::MenuItem;

/// Zona interactiva dentro de la tarjeta de un equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamCardZone {
    /// Franja superior: escudo, nombre, país, liga, OVR y estrellas.
    Header,
    /// Imagen de la cancha con la formación y la alineación.
    Pitch,
    /// Botón/etiqueta ONCE INICIAL debajo de la tarjeta.
    Eleven,
}

impl TeamCardZone {
    /// Las tres zonas, en orden de arriba hacia abajo.
    #[cfg(test)]
    pub const ALL: [TeamCardZone; 3] = [
        TeamCardZone::Header,
        TeamCardZone::Pitch,
        TeamCardZone::Eleven,
    ];

    /// Nombre corto para la pista de la pantalla.
    pub fn label(self) -> &'static str {
        match self {
            TeamCardZone::Header => "FRANJA",
            TeamCardZone::Pitch => "CANCHA",
            TeamCardZone::Eleven => "ONCE INICIAL",
        }
    }

    /// Qué hace la zona, en una línea.
    pub fn hint(self) -> &'static str {
        match self {
            TeamCardZone::Header => "cambia el equipo elegido",
            TeamCardZone::Pitch => "abre el once inicial",
            TeamCardZone::Eleven => "abre el once inicial",
        }
    }
}

/// Rectángulo en pantalla `(x, y, ancho, alto)`.
pub type ZoneRect = (i32, i32, i32, i32);

#[cfg(test)]
fn contains(rect: ZoneRect, x: i32, y: i32) -> bool {
    let (rx, ry, rw, rh) = rect;
    x >= rx && x < rx + rw && y >= ry && y < ry + rh
}

/// Alto de la franja superior de la tarjeta: título, escudo, nombre, país,
/// liga, estrellas y nivel. Debajo empieza la cancha.
pub const HEADER_HEIGHT: i32 = 140;

/// Zonas de una tarjeta de equipo ya dibujada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TeamCardZones {
    /// Tarjeta completa.
    pub card: ZoneRect,
    pub header: ZoneRect,
    pub pitch: ZoneRect,
    /// Botón ONCE INICIAL, debajo de la tarjeta.
    pub eleven: ZoneRect,
}

impl TeamCardZones {
    /// Zonas de una tarjeta en `(x, y)` de tamaño `w`×`h` con el botón
    /// ONCE INICIAL de alto `button_h` separado `gap` píxeles de la tarjeta.
    pub fn new(x: i32, y: i32, w: i32, h: i32, gap: i32, button_h: i32) -> Self {
        let card = (x, y, w, h);
        let header_h = HEADER_HEIGHT.min(h);
        let header = (x, y, w, header_h);
        // Misma cancha que dibuja `draw_team_card`: margen 18 y pie de tarjeta.
        let pitch = (x + 18, y + 146, (w - 36).max(1), (h - 220).max(1));
        let eleven = (x, y + h + gap, w, button_h);
        Self {
            card,
            header,
            pitch,
            eleven,
        }
    }

    /// Rectángulo de una zona.
    #[cfg(test)]
    pub fn rect(&self, zone: TeamCardZone) -> ZoneRect {
        match zone {
            TeamCardZone::Header => self.header,
            TeamCardZone::Pitch => self.pitch,
            TeamCardZone::Eleven => self.eleven,
        }
    }

    /// Hit-test: qué zona hay en `(x, y)`, si hay alguna.
    ///
    /// El botón y la cancha ganan sobre la franja: son zonas más chicas y
    /// específicas. Un clic fuera de todas no devuelve nada.
    #[cfg(test)]
    pub fn hit(&self, x: i32, y: i32) -> Option<TeamCardZone> {
        for zone in [TeamCardZone::Eleven, TeamCardZone::Pitch, TeamCardZone::Header] {
            if contains(self.rect(zone), x, y) {
                return Some(zone);
            }
        }
        None
    }
}

/// Índice del ítem del menú que activa una zona de la tarjeta de `column`
/// (0 = local, 1 = visitante).
///
/// La franja activa el ítem del equipo (`Local:` / `Visitante:`) y la cancha y
/// el botón ONCE INICIAL, el del editor de once (`Once inicial local` /
/// `Once inicial visitante`).
pub fn zone_menu_index(
    items: &[MenuItem],
    column: usize,
    zone: TeamCardZone,
) -> Option<usize> {
    let prefix = match (column, zone) {
        (0, TeamCardZone::Header) => "Local:",
        (1, TeamCardZone::Header) => "Visitante:",
        (0, _) => "Once inicial local",
        (1, _) => "Once inicial visitante",
        _ => return None,
    };
    items
        .iter()
        .position(|item| item.label.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_ui::{AppState, Screen};

    fn zones() -> TeamCardZones {
        // Tarjeta de 600×336 en (40, 100) con botón de 28 px.
        TeamCardZones::new(40, 100, 600, 336, 8, 28)
    }

    #[test]
    fn header_pitch_and_eleven_are_separate_click_zones() {
        let zones = zones();
        let center = |rect: ZoneRect| (rect.0 + rect.2 / 2, rect.1 + rect.3 / 2);
        for zone in TeamCardZone::ALL {
            let (x, y) = center(zones.rect(zone));
            assert_eq!(zones.hit(x, y), Some(zone), "{zone:?}");
        }
        // Un clic fuera de la tarjeta y del botón no hace nada.
        assert_eq!(zones.hit(0, 0), None);
        assert_eq!(zones.hit(700, 200), None);
        assert_eq!(zones.hit(40, 100 + 336 + 8 + 28), None);
        // La franja termina antes de que empiece la cancha.
        assert!(zones.pitch.1 >= zones.header.1 + zones.header.3);
    }

    #[test]
    fn every_zone_maps_to_its_menu_item() {
        let mut state = AppState::sample();
        state.navigate(Screen::FriendlySetup);
        let items = state.menu_items();
        for column in 0..2 {
            for zone in TeamCardZone::ALL {
                let index = zone_menu_index(&items, column, zone)
                    .unwrap_or_else(|| panic!("sin ítem para {column}/{zone:?}"));
                let label = &items[index].label;
                match zone {
                    TeamCardZone::Header => assert!(
                        label.starts_with(if column == 0 { "Local:" } else { "Visitante:" }),
                        "{label}"
                    ),
                    TeamCardZone::Pitch | TeamCardZone::Eleven => assert!(
                        label.starts_with("Once inicial"),
                        "{label}"
                    ),
                }
            }
        }
    }

    #[test]
    fn the_menu_reaches_every_zone_action_of_both_cards() {
        let mut state = AppState::sample();
        state.navigate(Screen::FriendlySetup);
        state.set_cursor(0);
        let count = state.menu_items().len();
        let mut seen = Vec::new();
        for _ in 0..count {
            seen.push(state.menu_items()[state.cursor].label.clone());
            state.cursor_down();
        }
        // Las zonas de cada tarjeta se activan con cuatro ítems: el del equipo
        // (franja) y el del once inicial (cancha y botón hacen lo mismo).
        let zones: Vec<String> = seen
            .iter()
            .filter(|label| label.starts_with("Local:") || label.starts_with("Visitante:") || label.starts_with("Once inicial"))
            .cloned()
            .collect();
        assert_eq!(zones.len(), 4, "{zones:?}");
        assert_eq!(zones.iter().filter(|label| label.starts_with("Local:")).count(), 1);
        assert_eq!(zones.iter().filter(|label| label.starts_with("Visitante:")).count(), 1);
        assert_eq!(zones.iter().filter(|label| label.starts_with("Once inicial")).count(), 2);
    }
}
