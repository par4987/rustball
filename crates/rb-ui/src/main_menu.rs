//! Modelo del menú principal: grilla de tarjetas grandes, panel de estado del
//! mundo y pie de teclas por dispositivo.
//!
//! Igual que [`crate::hub`], es lógica pura: resuelve la geometría (layout y
//! hit-test), arma las líneas de información y elige los atajos. El frontend
//! solo dibuja lo que este módulo describe.

use rb_data::TeamId;

use crate::hub::{CardGrid, Rect};
use crate::multiplayer::{MultiplayerSetup, SlotDevice};
use crate::screen::AppState;
use crate::text;

// ---------------------------------------------------------------------------
// Datos del frontend
// ---------------------------------------------------------------------------

/// Modo y resolución de pantalla. La UI pura no los conoce: se los pasa la app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenInfo {
    pub fullscreen: bool,
    pub width: u32,
    pub height: u32,
}

impl Default for ScreenInfo {
    fn default() -> Self {
        // Mismo valor que `DisplayConfig::default`: pantalla completa en 720p.
        Self {
            fullscreen: true,
            width: 1280,
            height: 720,
        }
    }
}

impl ScreenInfo {
    pub fn new(fullscreen: bool, width: u32, height: u32) -> Self {
        Self {
            fullscreen,
            width,
            height,
        }
    }

    /// Texto legible del estado de pantalla.
    pub fn label(&self) -> String {
        format!(
            "{} | {}x{}",
            if self.fullscreen {
                "Pantalla completa"
            } else {
                "Ventana"
            },
            self.width,
            self.height
        )
    }
}

/// Perfil de control que el jugador tiene activo ahora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlProfile {
    KeyboardMouse,
    Gamepad,
    Mixed,
}

impl ControlProfile {
    /// Deduce el perfil de los dispositivos asignados al partido.
    pub fn from_setup(setup: &MultiplayerSetup) -> Self {
        let devices: Vec<SlotDevice> = setup
            .active_slots()
            .iter()
            .map(|(_, device)| *device)
            .collect();
        let keyboard = devices.iter().any(|device| device.is_keyboard());
        let pad = devices.iter().any(|device| !device.is_keyboard());
        match (keyboard, pad) {
            (true, true) => ControlProfile::Mixed,
            (false, true) => ControlProfile::Gamepad,
            _ => ControlProfile::KeyboardMouse,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ControlProfile::KeyboardMouse => "Teclado + mouse",
            ControlProfile::Gamepad => "Gamepad",
            ControlProfile::Mixed => "Teclado + gamepad",
        }
    }

    /// Orden de los grupos del pie: el dispositivo activo va primero.
    pub fn device_order(self) -> [Device; 2] {
        match self {
            ControlProfile::KeyboardMouse => [Device::Keyboard, Device::Pad],
            ControlProfile::Gamepad => [Device::Pad, Device::Keyboard],
            ControlProfile::Mixed => [Device::Pad, Device::Keyboard],
        }
    }
}

/// Dispositivo de un grupo de teclas del pie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Keyboard,
    Pad,
}

impl Device {
    pub fn label(self) -> &'static str {
        match self {
            Device::Keyboard => "TECLADO + MOUSE",
            Device::Pad => "GAMEPAD",
        }
    }
}

// ---------------------------------------------------------------------------
// Estado del mundo
// ---------------------------------------------------------------------------

/// Tono semántico de una fila de estado (el frontend elige color).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    Normal,
    Accent,
    Good,
    Muted,
}

/// Fila del panel de estado: etiqueta fija y valor ya resuelto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    pub label: &'static str,
    pub value: String,
    pub tone: StatusTone,
}

impl StatusLine {
    fn new(label: &'static str, value: impl Into<String>, tone: StatusTone) -> Self {
        Self {
            label,
            value: value.into(),
            tone,
        }
    }
}

/// Equipo que representa el menú: el de la carrera, la leyenda o el amistoso.
pub fn featured_team(state: &AppState) -> Option<TeamId> {
    let candidate = state
        .career
        .as_ref()
        .map(|career| career.team)
        .or_else(|| state.legend.as_ref().map(|legend| legend.club))
        .or(state.friendly_home)
        .or_else(|| state.world.teams.keys().next().copied());
    candidate.filter(|team| state.world.team(*team).is_some())
}

/// Línea de temporada y tamaño del mundo para el encabezado.
pub fn world_headline(state: &AppState) -> String {
    format!(
        "Temporada {} | {} equipos | {} torneos",
        state.world.meta.season,
        state.world.teams.len(),
        state.world.competitions.len()
    )
}

/// Filas del panel de estado del mundo, en orden de lectura.
pub fn status_lines(state: &AppState, screen: ScreenInfo) -> Vec<StatusLine> {
    let mut lines = Vec::new();
    let team = featured_team(state);
    lines.push(match team {
        Some(team) => {
            let league = crate::picker::team_league(&state.world, team);
            let value = if league.is_empty() {
                text::team_name(&state.world, team)
            } else {
                format!("{} | {}", text::team_name(&state.world, team), league)
            };
            StatusLine::new("EQUIPO", value, StatusTone::Accent)
        }
        None => StatusLine::new("EQUIPO", "Sin equipo elegido", StatusTone::Muted),
    });
    lines.push(StatusLine::new(
        "MODO DE JUEGO",
        state.multiplayer.summary().replace(" · ", " | "),
        StatusTone::Normal,
    ));
    lines.push(StatusLine::new(
        "ÚLTIMA PARTIDA",
        match &state.last_match {
            Some(report) => report.summary(&state.world),
            None => "Todavía no jugaste ningún partido".into(),
        },
        if state.last_match.is_some() {
            StatusTone::Good
        } else {
            StatusTone::Muted
        },
    ));
    lines.push(StatusLine::new(
        "GUARDADO",
        if state.saves.is_empty() {
            "Sin partidas guardadas".to_string()
        } else if state.saves.len() == 1 {
            "1 partida guardada".to_string()
        } else {
            format!("{} partidas guardadas", state.saves.len())
        },
        if state.saves.is_empty() {
            StatusTone::Muted
        } else {
            StatusTone::Good
        },
    ));
    lines.push(StatusLine::new(
        "PANTALLA",
        screen.label(),
        StatusTone::Normal,
    ));
    lines.push(StatusLine::new(
        "CONTROLES",
        ControlProfile::from_setup(&state.multiplayer).label(),
        StatusTone::Normal,
    ));
    lines.push(StatusLine::new(
        "VERSIÓN",
        format!("Rustball v{}", env!("CARGO_PKG_VERSION")),
        StatusTone::Muted,
    ));
    lines
}

// ---------------------------------------------------------------------------
// Atajos y pie
// ---------------------------------------------------------------------------

/// Atajo numérico de una posición del menú: `1`..`9` para las nueve primeras.
pub fn shortcut_label(position: usize) -> Option<String> {
    if position < 9 {
        Some(format!("{}", position + 1))
    } else {
        None
    }
}

/// Grupo de teclas de un dispositivo en el pie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HintGroup {
    pub device: Device,
    pub hints: Vec<(&'static str, &'static str)>,
}

/// Teclas del pie para cada dispositivo, con el activo primero.
///
/// El teclado comparte el grupo con el mouse porque en el menú apuntan al mismo
/// cursor; el gamepad repite las acciones con sus botones.
pub fn footer_groups(profile: ControlProfile) -> Vec<HintGroup> {
    profile
        .device_order()
        .into_iter()
        .map(|device| HintGroup {
            device,
            hints: match device {
                Device::Keyboard => vec![
                    ("W/S", "NAVEGAR"),
                    ("ENTER", "ELEGIR"),
                    ("1-9", "ATAJO"),
                    ("ESC", "VOLVER"),
                    ("F10", "PANTALLA"),
                    ("MOUSE", "CLIC"),
                ],
                Device::Pad => vec![
                    ("DPAD", "NAVEGAR"),
                    ("A", "ELEGIR"),
                    ("B", "VOLVER"),
                ],
            },
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

/// Geometría completa del menú principal para un tamaño de framebuffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainMenuLayout {
    pub width: i32,
    pub height: i32,
    /// Franja superior: marca, título, migas y chips.
    pub header: Rect,
    /// Área útil entre encabezado y pie.
    pub content: Rect,
    /// Grilla de tarjetas grandes.
    pub grid: CardGrid,
    /// Panel lateral de estado; `None` en ventanas angostas.
    pub status: Option<Rect>,
    /// Franja inferior de teclas.
    pub footer: Rect,
}

impl MainMenuLayout {
    /// Calcula la geometría para `count` tarjetas.
    ///
    /// En pantallas anchas la grilla ocupa la izquierda (hasta dos columnas) y
    /// el estado del mundo va a la derecha; en ventanas angostas el estado se
    /// compacta y la grilla usa todo el ancho.
    pub fn for_size(width: i32, height: i32, count: usize) -> Self {
        let width = width.max(320);
        let height = height.max(240);
        let margin = (width / 48).clamp(12, 40);
        let gap = (width / 90).clamp(8, 18);
        let header_h = (height * 12 / 100).clamp(64, 108);
        // Con poco ancho el pie necesita dos filas para que no se pise el texto.
        let footer_h = if width < 980 { 64 } else { 46 };
        let header = Rect::new(0, 0, width, header_h);
        let footer = Rect::new(0, height - footer_h, width, footer_h);
        let content = Rect::new(
            margin,
            header_h + gap,
            (width - margin * 2).max(0),
            (height - header_h - footer_h - gap * 2).max(0),
        );

        let status_w = if width >= 900 {
            Some((content.w * 30 / 100).clamp(250, 400))
        } else {
            None
        };
        let grid_w = match status_w {
            Some(status_w) => content.w - status_w - gap,
            None => content.w,
        }
        .max(1);
        let grid_area = Rect::new(content.x, content.y, grid_w, content.h);
        let card_h = (height / 7).clamp(84, 160);
        let grid = CardGrid::layout(count, grid_area, 180, card_h, 2, gap);
        let status = status_w.map(|status_w| {
            Rect::new(
                content.x + grid_w + gap,
                content.y,
                status_w,
                content.h,
            )
        });
        Self {
            width,
            height,
            header,
            content,
            grid,
            status,
            footer,
        }
    }

    /// Índice de tarjeta bajo el punto, si hay alguna.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        self.grid.hit_test(x, y)
    }

    /// Rectángulo de la tarjeta `index`.
    pub fn card(&self, index: usize) -> Option<Rect> {
        self.grid.cards.get(index).copied()
    }

    /// ¿La grilla entra en una sola columna? (ventanas muy angostas)
    pub fn single_column(&self) -> bool {
        self.grid.cols == 1
    }

    /// ¿El pie se dibuja en dos filas?
    pub fn footer_stacked(&self) -> bool {
        self.width < 980
    }

    /// Mueve el cursor de la tarjeta `dx` lugares en la fila y `dy` filas.
    ///
    /// La grilla puede tener dos columnas: bajar con el gamepad debe ir a la
    /// tarjeta de abajo, no a la de al lado. Devuelve `true` si cambió.
    pub fn step_cursor(&self, state: &mut AppState, dx: isize, dy: isize) -> bool {
        let cards = crate::hub::cards_from_menu(&state.menu_items());
        let enabled: Vec<bool> = cards.iter().map(|card| !card.is_heading()).collect();
        let next = self.grid.grid_step(state.cursor, dx, dy, &enabled);
        if next == state.cursor {
            return false;
        }
        state.set_cursor(next);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::AppState;

    fn sample_state() -> AppState {
        AppState::sample()
    }

    #[test]
    fn layout_fits_the_reference_resolution() {
        let layout = MainMenuLayout::for_size(1280, 720, 9);
        assert_eq!(layout.grid.len(), 9);
        assert_eq!(layout.grid.cols, 2, "dos columnas en 720p");
        assert!(layout.status.is_some(), "hay panel de estado");
        // Encabezado y pie no se pisan con el contenido.
        assert!(layout.header.bottom() <= layout.content.y);
        assert!(layout.content.bottom() <= layout.footer.y);
        let status = layout.status.unwrap();
        assert!(!layout.grid.area.intersects(status));
        assert_eq!(status.right(), layout.content.right());
        for card in &layout.grid.cards {
            assert!(card.x >= layout.grid.area.x && card.y >= layout.grid.area.y);
            assert!(card.right() <= layout.grid.area.right());
            assert!(card.bottom() <= layout.grid.area.bottom());
        }
        // Todas las tarjetas entran en el área de contenido.
        for card in &layout.grid.cards {
            assert!(card.intersects(layout.content));
        }
    }

    #[test]
    fn layout_scales_to_1080p_and_keeps_two_columns() {
        let layout = MainMenuLayout::for_size(1920, 1080, 9);
        assert_eq!(layout.grid.cols, 2);
        assert!(layout.status.is_some());
        let status = layout.status.unwrap();
        assert!(status.w >= 250 && status.w <= 400);
        assert!(layout.grid.cards.iter().all(|card| card.h <= 160));
    }

    #[test]
    fn narrow_windows_stack_and_hide_the_status_panel() {
        let layout = MainMenuLayout::for_size(800, 600, 9);
        assert!(layout.status.is_none(), "sin panel lateral en 800px");
        assert!(layout.footer_stacked());
        assert_eq!(layout.grid.area.w, layout.content.w);
        let tiny = MainMenuLayout::for_size(360, 240, 9);
        assert!(tiny.single_column(), "una columna en ventanas mínimas");
        assert!(tiny.grid.cards.iter().all(|card| card.w > 0 && card.h > 0));
    }

    #[test]
    fn hit_test_roundtrips_every_card() {
        for (w, h) in [(1280, 720), (1920, 1080), (800, 600), (420, 320)] {
            let layout = MainMenuLayout::for_size(w, h, 9);
            for (index, card) in layout.grid.cards.iter().enumerate() {
                let (cx, cy) = card.center();
                assert_eq!(layout.hit_test(cx, cy), Some(index), "{w}×{h} #{index}");
                assert_eq!(layout.card(index), Some(*card));
            }
            assert_eq!(layout.hit_test(-50, -50), None);
            assert_eq!(layout.hit_test(w + 50, h + 50), None);
        }
    }

    #[test]
    fn grid_navigation_wraps_over_the_cards() {
        let layout = MainMenuLayout::for_size(1280, 720, 9);
        let enabled = [true; 9];
        assert_eq!(layout.grid.step(0, 1, &enabled), 1);
        assert_eq!(layout.grid.step(0, -1, &enabled), 8, "da la vuelta");
        // Bajar desde la fila 0 mantiene la columna.
        assert_eq!(layout.grid.grid_step(1, 0, 1, &enabled), 3);
    }

    #[test]
    fn step_cursor_moves_in_two_dimensions() {
        let mut state = sample_state();
        let layout = MainMenuLayout::for_size(1280, 720, state.menu_items().len());
        state.cursor = 0;
        assert!(layout.step_cursor(&mut state, 1, 0));
        assert_eq!(state.cursor, 1, "derecha: tarjeta vecina");
        assert!(layout.step_cursor(&mut state, 0, 1));
        assert_eq!(state.cursor, 3, "abajo: misma columna, otra fila");
        assert!(layout.step_cursor(&mut state, 0, -1));
        assert_eq!(state.cursor, 1);
        // Sin movimiento si la grilla no cambia de tarjeta.
        let mut single = sample_state();
        single.cursor = 0;
        let narrow = MainMenuLayout::for_size(360, 640, 1);
        assert!(!narrow.step_cursor(&mut single, 0, 1));
        assert_eq!(single.cursor, 0);
    }

    #[test]
    fn screen_info_labels_mode_and_resolution() {
        assert_eq!(
            ScreenInfo::new(true, 1920, 1080).label(),
            "Pantalla completa | 1920x1080"
        );
        assert_eq!(ScreenInfo::new(false, 800, 600).label(), "Ventana | 800x600");
        assert_eq!(ScreenInfo::default(), ScreenInfo::new(true, 1280, 720));
    }

    #[test]
    fn shortcuts_cover_the_first_nine_cards() {
        assert_eq!(shortcut_label(0).as_deref(), Some("1"));
        assert_eq!(shortcut_label(8).as_deref(), Some("9"));
        assert_eq!(shortcut_label(9), None);
    }

    #[test]
    fn footer_groups_put_the_active_device_first() {
        let keyboard = footer_groups(ControlProfile::KeyboardMouse);
        assert_eq!(keyboard[0].device, Device::Keyboard);
        assert_eq!(keyboard[1].device, Device::Pad);
        assert!(keyboard[0]
            .hints
            .iter()
            .any(|(key, _)| *key == "ENTER"));
        assert!(keyboard[0].hints.iter().any(|(key, _)| *key == "MOUSE"));
        assert!(keyboard[1].hints.iter().any(|(key, _)| *key == "DPAD"));

        let pad = footer_groups(ControlProfile::Gamepad);
        assert_eq!(pad[0].device, Device::Pad, "el gamepad activo va primero");

        for profile in [
            ControlProfile::KeyboardMouse,
            ControlProfile::Gamepad,
            ControlProfile::Mixed,
        ] {
            let groups = footer_groups(profile);
            assert_eq!(groups.len(), 2);
            assert!(groups.iter().all(|group| !group.hints.is_empty()));
            assert!(!profile.label().is_empty());
        }
    }

    #[test]
    fn control_profile_follows_the_match_devices() {
        use crate::multiplayer::MatchMode;
        let mut setup = MultiplayerSetup::new(MatchMode::OneVsCpu);
        assert_eq!(
            ControlProfile::from_setup(&setup),
            ControlProfile::KeyboardMouse
        );
        setup.set_device(0, SlotDevice::Gamepad(0));
        assert_eq!(ControlProfile::from_setup(&setup), ControlProfile::Gamepad);
        setup.set_mode(MatchMode::TwoPlayers);
        assert_eq!(ControlProfile::from_setup(&setup), ControlProfile::Mixed);
    }

    #[test]
    fn status_lines_report_the_world() {
        let state = sample_state();
        let lines = status_lines(&state, ScreenInfo::new(false, 1600, 900));
        let labels: Vec<&str> = lines.iter().map(|line| line.label).collect();
        assert_eq!(
            labels,
            vec![
                "EQUIPO",
                "MODO DE JUEGO",
                "ÚLTIMA PARTIDA",
                "GUARDADO",
                "PANTALLA",
                "CONTROLES",
                "VERSIÓN",
            ]
        );
        let value = |label: &str| {
            lines
                .iter()
                .find(|line| line.label == label)
                .map(|line| line.value.clone())
                .unwrap()
        };
        assert!(!value("EQUIPO").is_empty());
        assert!(value("MODO DE JUEGO").contains("1P vs PC"));
        assert!(value("PANTALLA").contains("1600x900"));
        assert!(value("PANTALLA").contains("Ventana"));
        assert!(value("VERSIÓN").contains(env!("CARGO_PKG_VERSION")));
        assert!(value("ÚLTIMA PARTIDA").contains("Todavía no"));
        assert!(value("CONTROLES").contains("Teclado"));
        assert!(lines.iter().all(|line| !line.value.is_empty()));
    }

    #[test]
    fn featured_team_follows_the_friendly_selection() {
        let mut state = sample_state();
        let teams: Vec<TeamId> = state.world.teams.keys().copied().take(2).collect();
        state.friendly_home = Some(teams[0]);
        assert_eq!(featured_team(&state), Some(teams[0]));
        state.friendly_home = Some(teams[1]);
        assert_eq!(featured_team(&state), Some(teams[1]));
        // Sin elección cae al primer equipo del mundo; el mundo de muestra
        // siempre tiene equipos.
        state.friendly_home = None;
        assert!(featured_team(&state).is_some());
        assert!(world_headline(&state).contains("Temporada"));
        assert!(world_headline(&state).contains("equipos"));
    }
}
