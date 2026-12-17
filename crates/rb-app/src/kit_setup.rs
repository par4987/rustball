//! Pantalla de equipaciones: elección manual de camisetas y árbitro.
//!
//! El partido ya resuelve kits sin choque de color automáticamente
//! ([`rb_ui::select_match_kits`]). Esta pantalla agrega el control manual que
//! falta: el jugador puede fijar la camiseta de campo y de arquero de cada
//! equipo, elegir la prioridad cuando los colores chocan y decidir el árbitro
//! (automático o un color fijo con el contraste estimado contra las cuatro
//! camisetas en cancha).
//!
//! Las preferencias se guardan con la configuración de la app
//! (`saves/display.json`, ver [`crate::display::DisplayConfig`]) y se aplican a
//! todos los partidos a través del estado activo ([`active_preferences`]), que
//! [`crate::match_wire::MatchKitColors::for_match`] consulta al resolver los
//! colores. Es lógica pura de presentación: se puede probar sin abrir ventana.

use std::cell::Cell;

use rb_core::json::Json;
use rb_data::{TeamId, World};
use rb_render::{text, Color, Framebuffer, Theme};
use rb_ui::{
    alternate_color, color_distance, KitPriority, Rgb, ALTERNATE_COUNT, CLASH_THRESHOLD,
    SAFETY_COLORS,
};

use crate::match_wire::{engine_rgb, MatchKitColors};

// ---------------------------------------------------------------------------
// Preferencias
// ---------------------------------------------------------------------------

/// Cómo se elige el color de la camiseta del árbitro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefereeMode {
    /// El motor elige el color más contrastante contra los cuatro kits.
    Auto,
    /// El jugador fija el color; la pantalla muestra el contraste estimado.
    Manual,
}

impl RefereeMode {
    pub fn label(self) -> &'static str {
        match self {
            RefereeMode::Auto => "Automático",
            RefereeMode::Manual => "Manual",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            RefereeMode::Auto => RefereeMode::Manual,
            RefereeMode::Manual => RefereeMode::Auto,
        }
    }
}

/// Color de árbitro manual por defecto: el amarillo clásico.
pub const DEFAULT_REFEREE: Rgb = Rgb::new(242, 208, 48);

/// Preferencias de equipación del partido (persistidas con la app).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KitPreferences {
    /// Camiseta de campo del local fijada a mano (`None` = automática).
    pub home_field: Option<Rgb>,
    /// Camiseta de arquero del local fijada a mano.
    pub home_goalkeeper: Option<Rgb>,
    /// Camiseta de campo del visitante fijada a mano.
    pub away_field: Option<Rgb>,
    /// Camiseta de arquero del visitante fijada a mano.
    pub away_goalkeeper: Option<Rgb>,
    /// Quién conserva su camiseta titular si hay choque.
    pub priority: KitPriority,
    pub referee_mode: RefereeMode,
    pub referee_color: Rgb,
}

impl Default for KitPreferences {
    fn default() -> Self {
        Self {
            home_field: None,
            home_goalkeeper: None,
            away_field: None,
            away_goalkeeper: None,
            priority: rb_ui::DEFAULT_KIT_PRIORITY,
            referee_mode: RefereeMode::Auto,
            referee_color: DEFAULT_REFEREE,
        }
    }
}

/// Lee un color opcional de un objeto JSON.
fn json_color(value: Option<&Json>) -> Option<Rgb> {
    value.and_then(Json::as_str).and_then(Rgb::from_hex)
}

/// Color opcional a JSON (`None` = automático).
fn color_json(color: Option<Rgb>) -> Json {
    match color {
        Some(color) => Json::Str(color.to_hex()),
        None => Json::Null,
    }
}

impl KitPreferences {
    /// Preferencias por defecto: todo automático salvo el árbitro.
    pub const DEFAULT: KitPreferences = KitPreferences {
        home_field: None,
        home_goalkeeper: None,
        away_field: None,
        away_goalkeeper: None,
        priority: KitPriority::Home,
        referee_mode: RefereeMode::Auto,
        referee_color: DEFAULT_REFEREE,
    };

    pub fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("home_field".into(), color_json(self.home_field)),
            ("home_goalkeeper".into(), color_json(self.home_goalkeeper)),
            ("away_field".into(), color_json(self.away_field)),
            ("away_goalkeeper".into(), color_json(self.away_goalkeeper)),
            (
                "priority".into(),
                Json::Str(match self.priority {
                    KitPriority::Home => "home".into(),
                    KitPriority::Away => "away".into(),
                }),
            ),
            (
                "referee_mode".into(),
                Json::Str(match self.referee_mode {
                    RefereeMode::Auto => "auto".into(),
                    RefereeMode::Manual => "manual".into(),
                }),
            ),
            ("referee_color".into(), Json::Str(self.referee_color.to_hex())),
        ])
    }

    /// Lee las preferencias; los campos faltantes quedan en su valor por defecto
    /// (archivos viejos sin esta opción siguen cargando).
    pub fn from_json(json: &Json) -> Self {
        let default = KitPreferences::default();
        Self {
            home_field: json_color(json.get("home_field")),
            home_goalkeeper: json_color(json.get("home_goalkeeper")),
            away_field: json_color(json.get("away_field")),
            away_goalkeeper: json_color(json.get("away_goalkeeper")),
            priority: match json.get("priority").and_then(Json::as_str) {
                Some("away") => KitPriority::Away,
                _ => default.priority,
            },
            referee_mode: match json.get("referee_mode").and_then(Json::as_str) {
                Some("manual") => RefereeMode::Manual,
                _ => RefereeMode::Auto,
            },
            referee_color: json_color(json.get("referee_color"))
                .unwrap_or(default.referee_color),
        }
    }
}

thread_local! {
    /// Preferencias vigentes para los partidos que se jueguen en este hilo.
    static ACTIVE: Cell<KitPreferences> = const { Cell::new(KitPreferences::DEFAULT) };
}

/// Fija las preferencias activas (al abrir la app y al editarlas).
pub fn set_active_preferences(preferences: KitPreferences) {
    ACTIVE.with(|active| active.set(preferences));
}

/// Preferencias activas para resolver los kits del partido.
pub fn active_preferences() -> KitPreferences {
    ACTIVE.with(|active| active.get())
}

// ---------------------------------------------------------------------------
// Resolución y validación
// ---------------------------------------------------------------------------

/// Color RGB de la UI como color del render.
pub fn render_rgb(color: Rgb) -> Color {
    Color::rgb(color.r, color.g, color.b)
}

/// Kits del partido con las preferencias aplicadas encima de la elección
/// automática: lo fijado a mano manda, lo demás sigue resolviéndose sin choque.
pub fn resolve_kits(
    world: &World,
    home: TeamId,
    away: TeamId,
    preferences: &KitPreferences,
) -> MatchKitColors {
    let auto = rb_ui::select_match_kits_with(
        &team_colors(world, home),
        &team_colors(world, away),
        preferences.priority,
    );
    let mut colors = MatchKitColors::from_kits(&auto);
    if let Some(color) = preferences.home_field {
        colors.home = render_rgb(color);
    }
    if let Some(color) = preferences.home_goalkeeper {
        colors.home_goalkeeper = render_rgb(color);
    }
    if let Some(color) = preferences.away_field {
        colors.away = render_rgb(color);
    }
    if let Some(color) = preferences.away_goalkeeper {
        colors.away_goalkeeper = render_rgb(color);
    }
    colors
}

fn team_colors(world: &World, team: TeamId) -> rb_data::TeamColors {
    world
        .team(team)
        .map(|team| team.colors.clone())
        .unwrap_or_default()
}

/// Resultado de revisar los kits elegidos: choques y contraste del árbitro.
#[derive(Debug, Clone, PartialEq)]
pub struct KitValidation {
    /// Pares de camisetas que se confunden, ya descritos para mostrar.
    pub clashes: Vec<String>,
    /// Contraste ΔE00 estimado del árbitro contra las cuatro camisetas.
    pub referee_contrast: f32,
    /// `true` si el árbitro se distingue con el mínimo del motor.
    pub referee_ok: bool,
}

/// Revisa los cuatro kits y el color del árbitro.
pub fn validate(colors: &MatchKitColors, referee: Rgb) -> KitValidation {
    let entries = [
        ("campo local", colors.home),
        ("arquero local", colors.home_goalkeeper),
        ("campo visitante", colors.away),
        ("arquero visitante", colors.away_goalkeeper),
    ];
    let mut clashes = Vec::new();
    for (index, (label_a, a)) in entries.iter().enumerate() {
        for (label_b, b) in &entries[index + 1..] {
            let distance = color_distance(rgb_of(*a), rgb_of(*b));
            if distance < CLASH_THRESHOLD {
                clashes.push(format!("{label_a} vs {label_b}: ΔE {distance:.0}"));
            }
        }
    }
    let on_pitch = [
        engine_rgb(colors.home),
        engine_rgb(colors.away),
        engine_rgb(colors.home_goalkeeper),
        engine_rgb(colors.away_goalkeeper),
    ];
    let referee_contrast =
        rb_sim::kits::referee_contrast(engine_rgb(render_rgb(referee)), &on_pitch);
    KitValidation {
        clashes,
        referee_contrast,
        referee_ok: referee_contrast >= rb_sim::kits::MIN_REFEREE_CONTRAST,
    }
}

fn rgb_of(color: Color) -> Rgb {
    Rgb::new(color.r(), color.g(), color.b())
}

/// Nombre corto de un color para la pantalla.
fn color_label(color: Rgb) -> String {
    color.to_hex()
}

// ---------------------------------------------------------------------------
// Estado de la pantalla
// ---------------------------------------------------------------------------

/// Fila editable de la pantalla de equipaciones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KitRow {
    HomeField,
    HomeGoalkeeper,
    AwayField,
    AwayGoalkeeper,
    Priority,
    RefereeMode,
    RefereeColor,
    Reset,
}

impl KitRow {
    /// Filas fijas, en orden de pantalla.
    pub const ALL: [KitRow; 8] = [
        KitRow::HomeField,
        KitRow::HomeGoalkeeper,
        KitRow::AwayField,
        KitRow::AwayGoalkeeper,
        KitRow::Priority,
        KitRow::RefereeMode,
        KitRow::RefereeColor,
        KitRow::Reset,
    ];

    pub fn label(self) -> &'static str {
        match self {
            KitRow::HomeField => "Local · camiseta de campo",
            KitRow::HomeGoalkeeper => "Local · arquero",
            KitRow::AwayField => "Visitante · camiseta de campo",
            KitRow::AwayGoalkeeper => "Visitante · arquero",
            KitRow::Priority => "Prioridad si hay choque",
            KitRow::RefereeMode => "Árbitro · modo",
            KitRow::RefereeColor => "Árbitro · color",
            KitRow::Reset => "Volver a automático",
        }
    }
}

/// Estado del editor de equipaciones: preferencias, cursor y equipos.
#[derive(Debug, Clone)]
pub struct KitSetupState {
    pub preferences: KitPreferences,
    pub home: TeamId,
    pub away: TeamId,
    cursor: usize,
}

impl KitSetupState {
    pub fn new(preferences: KitPreferences, home: TeamId, away: TeamId) -> Self {
        Self {
            preferences,
            home,
            away,
            cursor: 0,
        }
    }

    /// Filas visibles: el color del árbitro sólo se edita en modo manual.
    pub fn rows(&self) -> Vec<KitRow> {
        KitRow::ALL
            .into_iter()
            .filter(|row| {
                *row != KitRow::RefereeColor
                    || self.preferences.referee_mode == RefereeMode::Manual
            })
            .collect()
    }

    #[cfg(test)]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Fila bajo el cursor.
    pub fn current(&self) -> KitRow {
        let rows = self.rows();
        rows[self.cursor.min(rows.len().saturating_sub(1))]
    }

    /// Mueve el cursor por la lista visible.
    pub fn move_cursor(&mut self, delta: i32) {
        let len = self.rows().len();
        if len == 0 {
            return;
        }
        self.cursor = (self.cursor as i32 + delta).rem_euclid(len as i32) as usize;
    }

    /// Pone el cursor en una fila concreta (clic del mouse).
    pub fn set_cursor(&mut self, row: KitRow) {
        if let Some(index) = self.rows().iter().position(|candidate| *candidate == row) {
            self.cursor = index;
        }
    }

    /// Cambia el valor de la fila actual: `delta` recorre las opciones.
    pub fn cycle(&mut self, world: &World, delta: i32) {
        match self.current() {
            KitRow::HomeField => {
                self.preferences.home_field = cycle_color(
                    field_candidates(world, self.home),
                    self.preferences.home_field,
                    delta,
                )
            }
            KitRow::HomeGoalkeeper => {
                self.preferences.home_goalkeeper = cycle_color(
                    goalkeeper_candidates(world, self.home),
                    self.preferences.home_goalkeeper,
                    delta,
                )
            }
            KitRow::AwayField => {
                self.preferences.away_field = cycle_color(
                    field_candidates(world, self.away),
                    self.preferences.away_field,
                    delta,
                )
            }
            KitRow::AwayGoalkeeper => {
                self.preferences.away_goalkeeper = cycle_color(
                    goalkeeper_candidates(world, self.away),
                    self.preferences.away_goalkeeper,
                    delta,
                )
            }
            KitRow::Priority => {
                self.preferences.priority = match self.preferences.priority {
                    KitPriority::Home => KitPriority::Away,
                    KitPriority::Away => KitPriority::Home,
                }
            }
            KitRow::RefereeMode => {
                self.preferences.referee_mode = self.preferences.referee_mode.toggled()
            }
            KitRow::RefereeColor => {
                let palette = rb_sim::kits::REFEREE_KITS;
                let current = palette
                    .iter()
                    .position(|color| Rgb::new(color.r, color.g, color.b) == self.preferences.referee_color)
                    .unwrap_or(0) as i32;
                let next = (current + delta).rem_euclid(palette.len() as i32) as usize;
                let color = palette[next];
                self.preferences.referee_color = Rgb::new(color.r, color.g, color.b);
            }
            KitRow::Reset => {
                self.preferences = KitPreferences::default();
                self.cursor = 0;
            }
        }
    }

    /// Texto del valor actual de una fila.
    pub fn value_text(&self, world: &World, row: KitRow) -> String {
        let auto = rb_ui::select_match_kits_with(
            &team_colors(world, self.home),
            &team_colors(world, self.away),
            self.preferences.priority,
        );
        let optional = |color: Option<Rgb>, auto_color: Rgb| match color {
            Some(color) => color_label(color),
            None => format!("{} (auto)", color_label(auto_color)),
        };
        match row {
            KitRow::HomeField => optional(self.preferences.home_field, auto.outfield(rb_ui::TeamSide::Home)),
            KitRow::HomeGoalkeeper => optional(
                self.preferences.home_goalkeeper,
                auto.goalkeeper(rb_ui::TeamSide::Home),
            ),
            KitRow::AwayField => optional(self.preferences.away_field, auto.outfield(rb_ui::TeamSide::Away)),
            KitRow::AwayGoalkeeper => optional(
                self.preferences.away_goalkeeper,
                auto.goalkeeper(rb_ui::TeamSide::Away),
            ),
            KitRow::Priority => self.preferences.priority.label().to_string(),
            KitRow::RefereeMode => self.preferences.referee_mode.label().to_string(),
            KitRow::RefereeColor => color_label(self.preferences.referee_color),
            KitRow::Reset => "Enter".to_string(),
        }
    }

    /// Kits resueltos con las preferencias actuales.
    pub fn resolved_kits(&self, world: &World) -> MatchKitColors {
        resolve_kits(world, self.home, self.away, &self.preferences)
    }

    /// Validación de los kits actuales.
    pub fn validation(&self, world: &World) -> KitValidation {
        validate(&self.resolved_kits(world), self.preferences.referee_color)
    }
}

/// Recorre la lista de candidatos y guarda la elección (o vuelve a automático).
fn cycle_color(candidates: Vec<Rgb>, current: Option<Rgb>, delta: i32) -> Option<Rgb> {
    if candidates.is_empty() {
        return current;
    }
    let index = current
        .and_then(|color| candidates.iter().position(|candidate| *candidate == color))
        .map(|index| index as i32)
        .unwrap_or(-1);
    let next = (index + delta).rem_euclid(candidates.len() as i32) as usize;
    Some(candidates[next])
}

/// Candidatos de camiseta de campo para un equipo: titular, suplente,
/// alternativas derivadas y paleta de seguridad.
pub fn field_candidates(world: &World, team: TeamId) -> Vec<Rgb> {
    let colors = team_colors(world, team);
    let primary = Rgb::from_hex(&colors.primary).unwrap_or(Rgb::GRAY);
    let secondary = Rgb::from_hex(&colors.secondary).unwrap_or(Rgb::GRAY);
    let mut out = vec![primary, secondary];
    for index in 0..ALTERNATE_COUNT {
        out.push(alternate_color(primary, index));
        out.push(alternate_color(secondary, index));
    }
    out.extend(SAFETY_COLORS);
    out.dedup();
    out
}

/// Candidatos de camiseta de arquero para un equipo.
pub fn goalkeeper_candidates(world: &World, team: TeamId) -> Vec<Rgb> {
    let colors = team_colors(world, team);
    let base = Rgb::from_hex(&colors.goalkeeper).unwrap_or(Rgb::GREEN);
    let mut out = vec![base];
    for index in 0..ALTERNATE_COUNT {
        out.push(alternate_color(base, index));
    }
    out.extend(SAFETY_COLORS);
    out.dedup();
    out
}

// ---------------------------------------------------------------------------
// Dibujo
// ---------------------------------------------------------------------------

/// Zona clickeable de una fila: índice visible y rectángulo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KitHit {
    pub row: KitRow,
    pub rect: (i32, i32, i32, i32),
}

/// Fila bajo el puntero, si el clic cae en una fila editable.
pub fn hit_row(hits: &[KitHit], x: i32, y: i32) -> Option<KitRow> {
    hits.iter()
        .find(|hit| {
            let (rx, ry, rw, rh) = hit.rect;
            x >= rx && x < rx + rw && y >= ry && y < ry + rh
        })
        .map(|hit| hit.row)
}

/// Dibuja la pantalla de equipaciones y devuelve las filas clickeables.
///
/// Todo el contenido se recorta al panel: en ventanas chicas las filas se
/// achican y la validación se muestra en menos líneas, nunca fuera de pantalla.
pub fn draw(
    fb: &mut Framebuffer,
    theme: &Theme,
    world: &World,
    state: &KitSetupState,
    team_names: (&str, &str),
) -> Vec<KitHit> {
    let width = fb.width() as i32;
    let height = fb.height() as i32;
    let panel_w = (width as f32 * 0.86) as i32;
    let panel_h = (height as f32 * 0.88) as i32;
    let x = (width - panel_w) / 2;
    let y = (height - panel_h) / 2;
    fb.fill_rounded_rect(x, y, panel_w, panel_h, 12, Color::rgb(8, 16, 14));
    fb.draw_rect(x, y, panel_w, panel_h, theme.accent);
    let title = "EQUIPACIONES";
    text::draw_text(fb, x + 28, y + 18, title, theme.accent, 3);
    let subtitle = "Local y visitante · campo y arquero · árbitro";
    text::draw_text(fb, x + 28, y + 46, subtitle, theme.dim, 1);

    let colors = state.resolved_kits(world);
    let validation = state.validation(world);
    let inner_x = x + 28;
    let inner_w = panel_w - 56;
    let preview_y = y + 70;
    let preview_h = 108;
    let preview_w = (inner_w - 20) / 2;
    for (index, (name, field, keeper)) in [
        (team_names.0, colors.home, colors.home_goalkeeper),
        (team_names.1, colors.away, colors.away_goalkeeper),
    ]
    .into_iter()
    .enumerate()
    {
        let px = inner_x + index as i32 * (preview_w + 20);
        fb.fill_rounded_rect(px, preview_y, preview_w, preview_h, 8, theme.panel);
        fb.draw_rect(px, preview_y, preview_w, preview_h, theme.panel_border);
        let name = text::truncate(name, preview_w - 24, 1);
        text::draw_text(fb, px + 12, preview_y + 10, &name, theme.text, 1);
        // Camiseta de campo: franja grande con el color y su hex.
        fb.fill_rounded_rect(px + 12, preview_y + 28, preview_w / 2 - 20, 46, 6, field);
        fb.draw_rect(px + 12, preview_y + 28, preview_w / 2 - 20, 46, theme.panel_border);
        text::draw_text(
            fb,
            px + 12,
            preview_y + 80,
            &format!("CAMPO {}", color_label(rgb_of(field))),
            theme.dim,
            1,
        );
        let gk_x = px + preview_w / 2 + 8;
        fb.fill_rounded_rect(gk_x, preview_y + 28, preview_w / 2 - 20, 46, 6, keeper);
        fb.draw_rect(gk_x, preview_y + 28, preview_w / 2 - 20, 46, theme.panel_border);
        text::draw_text(
            fb,
            gk_x,
            preview_y + 80,
            &format!("ARQ {}", color_label(rgb_of(keeper))),
            theme.dim,
            1,
        );
    }

    // Filas editables.
    let rows = state.rows();
    let row_y = preview_y + preview_h + 16;
    let row_h = 28;
    let mut hits = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let ry = row_y + index as i32 * row_h;
        if ry + row_h > y + panel_h - 92 {
            break;
        }
        let selected = index == state.cursor;
        if selected {
            fb.fill_rounded_rect(
                inner_x - 6,
                ry,
                inner_w + 12,
                row_h - 2,
                6,
                theme.accent.shade(0.25),
            );
        }
        text::draw_text(
            fb,
            inner_x,
            ry + 6,
            row.label(),
            if selected { theme.accent } else { theme.text },
            1,
        );
        let value = state.value_text(world, *row);
        let value = text::truncate(&value, inner_w / 2, 1);
        text::draw_text(
            fb,
            inner_x + inner_w - text::text_width(&value, 1),
            ry + 6,
            &value,
            if selected { theme.accent } else { theme.dim },
            1,
        );
        hits.push(KitHit {
            row: *row,
            rect: (inner_x - 6, ry, inner_w + 12, row_h - 2),
        });
    }

    // Validación: choques de color y contraste del árbitro.
    let info_y = y + panel_h - 84;
    fb.fill_rect(inner_x, info_y - 8, inner_w, 1, theme.panel_border);
    let clash_text = if validation.clashes.is_empty() {
        "Sin choques entre las cuatro camisetas.".to_string()
    } else {
        format!("Choque: {}", validation.clashes.join(" · "))
    };
    let clash_text = text::truncate(
        &clash_text,
        inner_w,
        1,
    );
    text::draw_text(
        fb,
        inner_x,
        info_y,
        &clash_text,
        if validation.clashes.is_empty() {
            theme.success
        } else {
            theme.error
        },
        1,
    );
    let referee_text = format!(
        "Árbitro {}: contraste ΔE {:.0} ({})",
        color_label(state.preferences.referee_color),
        validation.referee_contrast,
        if validation.referee_ok {
            "se distingue"
        } else {
            "insuficiente"
        }
    );
    text::draw_text(
        fb,
        inner_x,
        info_y + 18,
        &text::truncate(&referee_text, inner_w, 1),
        if validation.referee_ok {
            theme.text
        } else {
            theme.error
        },
        1,
    );
    // Barra del contraste: mínimo del motor marcado a la izquierda.
    let bar_y = info_y + 36;
    let bar_w = inner_w.min(520);
    fb.fill_rounded_rect(inner_x, bar_y, bar_w, 8, 3, theme.panel_border);
    let fill = ((validation.referee_contrast / 80.0).clamp(0.0, 1.0) * bar_w as f32) as i32;
    fb.fill_rounded_rect(
        inner_x,
        bar_y,
        fill.max(2),
        8,
        3,
        if validation.referee_ok {
            theme.success
        } else {
            theme.error
        },
    );
    let threshold = (rb_sim::kits::MIN_REFEREE_CONTRAST / 80.0 * bar_w as f32) as i32;
    fb.fill_rect(inner_x + threshold, bar_y - 2, 1, 12, theme.text);

    let hint = "W/S fila · A/D cambia · Enter aplica · F4/Esc cierra";
    text::draw_text(
        fb,
        x + (panel_w - text::text_width(hint, 1)) / 2,
        y + panel_h - 24,
        hint,
        theme.dim,
        1,
    );
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::World;

    fn teams() -> (World, TeamId, TeamId) {
        let world = World::sample();
        let mut ids: Vec<TeamId> = world.teams.keys().copied().collect();
        ids.sort();
        (world, ids[0], ids[1])
    }

    #[test]
    fn default_preferences_match_the_automatic_selection() {
        let (world, home, away) = teams();
        let preferences = KitPreferences::default();
        let resolved = resolve_kits(&world, home, away, &preferences);
        let auto = MatchKitColors::from_kits(&rb_ui::select_match_kits(
            &team_colors(&world, home),
            &team_colors(&world, away),
        ));
        assert_eq!(resolved, auto);
    }

    #[test]
    fn manual_colors_override_the_automatic_ones() {
        let (world, home, away) = teams();
        let mut preferences = KitPreferences::default();
        preferences.home_field = Some(Rgb::new(10, 20, 30));
        preferences.away_goalkeeper = Some(Rgb::new(200, 10, 40));
        let resolved = resolve_kits(&world, home, away, &preferences);
        assert_eq!(resolved.home, Color::rgb(10, 20, 30));
        assert_eq!(resolved.away_goalkeeper, Color::rgb(200, 10, 40));
    }

    #[test]
    fn validation_reports_clashes_and_referee_contrast() {
        let (world, home, away) = teams();
        let mut preferences = KitPreferences::default();
        // Las dos camisetas de campo iguales: choque seguro.
        preferences.home_field = Some(Rgb::RED);
        preferences.away_field = Some(Rgb::RED);
        let colors = resolve_kits(&world, home, away, &preferences);
        let validation = validate(&colors, preferences.referee_color);
        assert!(!validation.clashes.is_empty());
        assert!(validation.referee_contrast >= 0.0);
        // Con un árbitro igual a una camiseta el contraste es mínimo.
        let same = validate(&colors, rgb_of(colors.home));
        assert!(same.referee_contrast < validation.referee_contrast.max(1.0));
    }

    #[test]
    fn preferences_round_trip_through_json() {
        let mut preferences = KitPreferences::default();
        preferences.home_field = Some(Rgb::new(1, 2, 3));
        preferences.away_goalkeeper = Some(Rgb::new(250, 240, 230));
        preferences.priority = KitPriority::Away;
        preferences.referee_mode = RefereeMode::Manual;
        preferences.referee_color = Rgb::new(9, 8, 7);
        let json = preferences.to_json();
        let text = json.to_string_pretty();
        let parsed = rb_core::json::parse(&text).unwrap();
        assert_eq!(KitPreferences::from_json(&parsed), preferences);
        // Un objeto vacío cae en los valores por defecto.
        assert_eq!(
            KitPreferences::from_json(&Json::Obj(Vec::new())),
            KitPreferences::default()
        );
    }

    #[test]
    fn cycling_rows_changes_values_and_reset_restores_defaults() {
        let (world, home, away) = teams();
        let mut state = KitSetupState::new(KitPreferences::default(), home, away);
        assert_eq!(state.current(), KitRow::HomeField);
        state.cycle(&world, 1);
        assert!(state.preferences.home_field.is_some());
        let first = state.preferences.home_field;
        state.cycle(&world, 1);
        assert_ne!(state.preferences.home_field, first);
        // La fila del color del árbitro sólo aparece en modo manual.
        assert!(!state.rows().contains(&KitRow::RefereeColor));
        state.set_cursor(KitRow::RefereeMode);
        state.cycle(&world, 1);
        assert_eq!(state.preferences.referee_mode, RefereeMode::Manual);
        assert!(state.rows().contains(&KitRow::RefereeColor));
        state.set_cursor(KitRow::Reset);
        state.cycle(&world, 1);
        assert_eq!(state.preferences, KitPreferences::default());
        assert_eq!(state.cursor(), 0);
    }

    #[test]
    fn referee_color_cycles_inside_the_engine_palette() {
        let (world, home, away) = teams();
        let mut state = KitSetupState::new(KitPreferences::default(), home, away);
        state.set_cursor(KitRow::RefereeMode);
        state.cycle(&world, 1);
        state.set_cursor(KitRow::RefereeColor);
        let before = state.preferences.referee_color;
        state.cycle(&world, 1);
        let after = state.preferences.referee_color;
        assert_ne!(before, after);
        assert!(rb_sim::kits::REFEREE_KITS
            .iter()
            .any(|color| Rgb::new(color.r, color.g, color.b) == after));
    }

    #[test]
    fn drawing_fits_inside_the_framebuffer_and_returns_row_hits() {
        let (world, home, away) = teams();
        let state = KitSetupState::new(KitPreferences::default(), home, away);
        let theme = Theme::default();
        let mut fb = Framebuffer::new(1280, 720);
        let hits = draw(&mut fb, &theme, &world, &state, ("Local", "Visitante"));
        assert!(!hits.is_empty());
        for hit in &hits {
            let (x, y, w, h) = hit.rect;
            assert!(x >= 0 && y >= 0 && x + w <= fb.width() as i32 && y + h <= fb.height() as i32);
        }
        // En una ventana chica también entra todo.
        let mut small = Framebuffer::new(640, 480);
        let hits = draw(&mut small, &theme, &world, &state, ("Local", "Visitante"));
        for hit in &hits {
            let (x, y, w, h) = hit.rect;
            assert!(x >= 0 && y >= 0 && x + w <= 640 && y + h <= 480);
        }
    }

    #[test]
    fn active_preferences_are_thread_local_state() {
        set_active_preferences(KitPreferences::default());
        assert_eq!(active_preferences(), KitPreferences::default());
        let mut changed = KitPreferences::default();
        changed.referee_mode = RefereeMode::Manual;
        set_active_preferences(changed);
        assert_eq!(active_preferences(), changed);
        set_active_preferences(KitPreferences::default());
    }
}
