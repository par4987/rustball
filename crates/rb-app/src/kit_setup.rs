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
use rb_render::{
    draw_mesh, text, Camera, Color, DepthBuffer, Framebuffer, Lighting, Mesh3, Theme, Transform3,
    Vec3,
};
use rb_ui::{
    alternate_color, color_distance, KitPriority, Rgb, ALTERNATE_COUNT, CLASH_THRESHOLD,
    SAFETY_COLORS,
};

use crate::match_wire::{engine_rgb, on_pitch_rgb, player_kit, MatchKitColors};
use crate::player_model::{
    player_mesh_with_kit, referee_mesh, skin_tone, PlayerBuild, PlayerDetail, PlayerKit, ShirtName,
};
use crate::player_rig::{rig_for, GaitInput, PlayerRig};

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

    pub fn to_json(self) -> Json {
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
    // Indumentaria completa desde rb-data: el club aporta secundario, short,
    // medias y patrón. El color de camiseta ya resuelto (choque de colores o
    // preferencia manual) manda sobre el declarado, pero el resto se conserva.
    if let Some(team) = world.team(home) {
        let team_kits = team.kits();
        colors.home_wear = player_kit(colors.home, &team_kits.home);
        colors.home_goalkeeper_wear = player_kit(colors.home_goalkeeper, team_kits.keeper());
    }
    if let Some(team) = world.team(away) {
        let team_kits = team.kits();
        colors.away_wear = player_kit(colors.away, &team_kits.away);
        colors.away_goalkeeper_wear = player_kit(colors.away_goalkeeper, team_kits.keeper());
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
    format!("{} {}", color_name(color), color.to_hex())
}

/// Equipaciones arbitrales extra además de las del motor.
///
/// La paleta del motor trae los tonos base; acá se suman los colores clásicos
/// de árbitro (azul, gris, granate, rosa…) para que haya más para elegir. El
/// contraste se sigue midiendo con la función del motor.
pub const EXTRA_REFEREE_KITS: [(&str, Rgb); 10] = [
    ("Azul marino", Rgb::new(28, 56, 132)),
    ("Azul", Rgb::new(0, 122, 204)),
    ("Gris", Rgb::new(120, 124, 132)),
    ("Granate", Rgb::new(128, 24, 52)),
    ("Rosa", Rgb::new(236, 128, 172)),
    ("Verde azulado", Rgb::new(16, 128, 112)),
    ("Marrón", Rgb::new(122, 82, 44)),
    ("Mostaza", Rgb::new(196, 164, 24)),
    ("Lila", Rgb::new(176, 152, 224)),
    ("Crema", Rgb::new(236, 226, 196)),
];

/// Nombres de las equipaciones del motor, en su orden.
const ENGINE_REFEREE_NAMES: [&str; 8] = [
    "Amarillo clásico",
    "Negro",
    "Blanco",
    "Cian",
    "Magenta",
    "Naranja",
    "Violeta",
    "Rojo",
];

/// Paleta completa de equipaciones arbitrales con su nombre: primero las del
/// motor y después las extra, sin repetir colores.
pub fn referee_palette() -> Vec<(&'static str, Rgb)> {
    let mut out: Vec<(&'static str, Rgb)> = Vec::new();
    for (index, color) in rb_sim::kits::REFEREE_KITS.iter().enumerate() {
        let rgb = Rgb::new(color.r, color.g, color.b);
        if !out.iter().any(|(_, existing)| *existing == rgb) {
            out.push((ENGINE_REFEREE_NAMES.get(index).copied().unwrap_or("Árbitro"), rgb));
        }
    }
    for (name, color) in EXTRA_REFEREE_KITS {
        if !out.iter().any(|(_, existing)| *existing == color) {
            out.push((name, color));
        }
    }
    out
}

/// Nombre aproximado de un color por cercanía a una tabla de tonos básicos.
pub fn color_name(color: Rgb) -> &'static str {
    const NAMES: [(&str, Rgb); 17] = [
        ("Negro", Rgb::new(16, 16, 20)),
        ("Gris", Rgb::new(128, 128, 132)),
        ("Blanco", Rgb::new(244, 244, 246)),
        ("Rojo", Rgb::new(208, 32, 40)),
        ("Granate", Rgb::new(128, 24, 52)),
        ("Naranja", Rgb::new(246, 132, 36)),
        ("Amarillo", Rgb::new(242, 208, 48)),
        ("Mostaza", Rgb::new(196, 164, 24)),
        ("Verde", Rgb::new(46, 140, 60)),
        ("Verde azulado", Rgb::new(16, 128, 112)),
        ("Cian", Rgb::new(40, 200, 216)),
        ("Celeste", Rgb::new(110, 176, 228)),
        ("Azul", Rgb::new(30, 80, 196)),
        ("Azul marino", Rgb::new(24, 40, 96)),
        ("Violeta", Rgb::new(120, 64, 216)),
        ("Rosa", Rgb::new(236, 128, 172)),
        ("Marrón", Rgb::new(122, 82, 44)),
    ];
    NAMES
        .iter()
        .min_by(|a, b| {
            color_distance(color, a.1)
                .partial_cmp(&color_distance(color, b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(name, _)| *name)
        .unwrap_or("Color")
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

// ---------------------------------------------------------------------------
// Rotación de las vistas previas
// ---------------------------------------------------------------------------

/// Figura de la vista previa que se puede girar.
///
/// Cada equipo muestra a su jugador de campo y a su arquero con la
/// indumentaria resuelta para el partido; debajo va el árbitro con su color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewTarget {
    HomeField,
    HomeGoalkeeper,
    AwayField,
    AwayGoalkeeper,
    Referee,
}

impl PreviewTarget {
    /// Cuántas figuras hay.
    pub const COUNT: usize = 5;

    /// Todas, en el orden de la pantalla.
    pub const ALL: [PreviewTarget; Self::COUNT] = [
        PreviewTarget::HomeField,
        PreviewTarget::HomeGoalkeeper,
        PreviewTarget::AwayField,
        PreviewTarget::AwayGoalkeeper,
        PreviewTarget::Referee,
    ];

    /// Lugar en [`PreviewTarget::ALL`].
    pub fn index(self) -> usize {
        match self {
            PreviewTarget::HomeField => 0,
            PreviewTarget::HomeGoalkeeper => 1,
            PreviewTarget::AwayField => 2,
            PreviewTarget::AwayGoalkeeper => 3,
            PreviewTarget::Referee => 4,
        }
    }

    /// Nombre corto para la pantalla (sin nombres de equipo, que cambian).
    pub fn label(self) -> &'static str {
        match self {
            PreviewTarget::HomeField => "LOCAL CAMPO",
            PreviewTarget::HomeGoalkeeper => "LOCAL ARQUERO",
            PreviewTarget::AwayField => "VISITANTE CAMPO",
            PreviewTarget::AwayGoalkeeper => "VISITANTE ARQUERO",
            PreviewTarget::Referee => "ARBITRO",
        }
    }

    /// Es la figura del arquero (guantes y manga larga).
    pub fn is_goalkeeper(self) -> bool {
        matches!(
            self,
            PreviewTarget::HomeGoalkeeper | PreviewTarget::AwayGoalkeeper
        )
    }

    /// Siguiente figura, circular.
    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::COUNT]
    }

    /// Figura anterior, circular.
    pub fn previous(self) -> Self {
        Self::ALL[(self.index() + Self::COUNT - 1) % Self::COUNT]
    }

    /// Desfase del giro automático: las cinco figuras no arrancan alineadas.
    pub fn auto_phase(self) -> f32 {
        self.index() as f32 * (360.0 / Self::COUNT as f32)
    }
}

/// Normaliza un ángulo a 0..360 (también negativos y valores enormes).
pub fn wrap_degrees(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    angle.rem_euclid(360.0)
}

/// Rotación de una figura: automática con el reloj o fija a mano.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewRotation {
    /// Ángulo manual 0..360; sólo vale con [`PreviewRotation::is_manual`].
    angle: f32,
    /// El giro automático está en pausa porque se giró a mano.
    manual: bool,
}

impl Default for PreviewRotation {
    fn default() -> Self {
        Self {
            angle: 0.0,
            manual: false,
        }
    }
}

impl PreviewRotation {
    /// Grados por segundo del giro automático: una vuelta cada 20 segundos.
    pub const AUTO_DEGREES_PER_SECOND: f32 = 18.0;

    /// El giro automático está en pausa.
    pub fn is_manual(self) -> bool {
        self.manual
    }

    /// Ángulo que se dibuja en `time`: el manual o el del reloj con `phase`.
    pub fn angle_at(self, time: f32, phase: f32) -> f32 {
        if self.manual {
            wrap_degrees(self.angle)
        } else {
            auto_angle(time, phase)
        }
    }

    /// Gira a mano `delta` grados: congela el ángulo actual y lo mueve.
    pub fn rotate(&mut self, delta: f32, time: f32, phase: f32) {
        let delta = if delta.is_finite() { delta } else { 0.0 };
        let base = self.angle_at(time, phase);
        self.manual = true;
        self.angle = wrap_degrees(base + delta);
    }

    /// Vuelve al giro automático.
    pub fn resume_auto(&mut self) {
        self.manual = false;
    }
}

/// Ángulo automático 0..360 para un instante y un desfase dados.
pub fn auto_angle(time: f32, phase: f32) -> f32 {
    let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
    wrap_degrees(time * PreviewRotation::AUTO_DEGREES_PER_SECOND + phase)
}

/// Indicación textual de qué lado de la figura se está viendo.
pub fn profile_label(angle: f32) -> &'static str {
    let angle = wrap_degrees(angle);
    if angle < 45.0 || angle >= 315.0 {
        "FRENTE"
    } else if angle < 135.0 {
        "PERFIL"
    } else if angle < 225.0 {
        "ESPALDA"
    } else {
        "PERFIL"
    }
}

/// Texto del ángulo para la pantalla (la fuente no tiene el signo de grado).
pub fn angle_label(angle: f32) -> String {
    let angle = wrap_degrees(angle);
    format!("{angle:.0} {}", profile_label(angle))
}

/// Estado del editor de equipaciones: preferencias, cursor y equipos.
#[derive(Debug, Clone)]
pub struct KitSetupState {
    pub preferences: KitPreferences,
    pub home: TeamId,
    pub away: TeamId,
    cursor: usize,
    /// Figura que giran las teclas, el stick y el arrastre del mouse.
    active_preview: PreviewTarget,
    /// Rotación propia de cada figura, en el orden de [`PreviewTarget::ALL`].
    rotations: [PreviewRotation; PreviewTarget::COUNT],
}

impl KitSetupState {
    pub fn new(preferences: KitPreferences, home: TeamId, away: TeamId) -> Self {
        Self {
            preferences,
            home,
            away,
            cursor: 0,
            active_preview: PreviewTarget::HomeField,
            rotations: [PreviewRotation::default(); PreviewTarget::COUNT],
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

    /// Figura que giran los controles manuales.
    pub fn active_preview(&self) -> PreviewTarget {
        self.active_preview
    }

    /// Elige qué figura giran los controles manuales.
    pub fn set_active_preview(&mut self, target: PreviewTarget) {
        self.active_preview = target;
    }

    /// Recorre las figuras (Tab, D-pad del gamepad).
    pub fn cycle_preview(&mut self, delta: i32) {
        let mut target = self.active_preview;
        for _ in 0..delta.unsigned_abs() {
            target = if delta > 0 {
                target.next()
            } else {
                target.previous()
            };
        }
        self.active_preview = target;
    }

    /// Ángulo dibujado de una figura en `time` (manual si se giró a mano).
    pub fn angle_of(&self, target: PreviewTarget, time: f32) -> f32 {
        self.rotations[target.index()].angle_at(time, target.auto_phase())
    }

    /// Esa figura está pausada por giro manual.
    pub fn is_manual(&self, target: PreviewTarget) -> bool {
        self.rotations[target.index()].is_manual()
    }

    /// Gira a mano una figura `delta` grados (la rotación automática se pausa).
    pub fn rotate_preview(&mut self, target: PreviewTarget, delta: f32, time: f32) {
        self.rotations[target.index()].rotate(delta, time, target.auto_phase());
    }

    /// Gira a mano la figura activa.
    pub fn rotate_active(&mut self, delta: f32, time: f32) {
        self.rotate_preview(self.active_preview, delta, time);
    }

    /// Devuelve una figura al giro automático.
    pub fn resume_auto(&mut self, target: PreviewTarget) {
        self.rotations[target.index()].resume_auto();
    }

    /// Devuelve todas las figuras al giro automático.
    pub fn resume_auto_all(&mut self) {
        for target in PreviewTarget::ALL {
            self.resume_auto(target);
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
                let palette = referee_palette();
                let current = palette
                    .iter()
                    .position(|(_, color)| *color == self.preferences.referee_color)
                    .unwrap_or(0) as i32;
                let next = (current + delta).rem_euclid(palette.len() as i32) as usize;
                self.preferences.referee_color = palette[next].1;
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
        validate(&self.resolved_kits(world), self.referee_color(world))
    }

    /// Color efectivo del árbitro: el fijado a mano o el que elige el motor
    /// contra las cuatro camisetas en cancha.
    pub fn referee_color(&self, world: &World) -> Rgb {
        match self.preferences.referee_mode {
            RefereeMode::Manual => self.preferences.referee_color,
            RefereeMode::Auto => {
                let chosen = rb_sim::kits::referee_kit(&on_pitch_rgb(&self.resolved_kits(world)));
                Rgb::new(chosen.r, chosen.g, chosen.b)
            }
        }
    }

    /// Indumentaria que muestra una figura: la resuelta para el partido
    /// (campo y arquero de cada equipo) o la del árbitro.
    pub fn wear_of(&self, world: &World, target: PreviewTarget) -> PlayerKit {
        let colors = self.resolved_kits(world);
        match target {
            PreviewTarget::HomeField => colors.home_wear,
            PreviewTarget::HomeGoalkeeper => colors.home_goalkeeper_wear,
            PreviewTarget::AwayField => colors.away_wear,
            PreviewTarget::AwayGoalkeeper => colors.away_goalkeeper_wear,
            PreviewTarget::Referee => PlayerKit::referee(render_rgb(self.referee_color(world))),
        }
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

/// Zona clickeable (y arrastrable) de una figura de la vista previa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KitPreviewHit {
    pub target: PreviewTarget,
    pub rect: (i32, i32, i32, i32),
}

/// Figura bajo el puntero, si el clic cae en una vista previa.
pub fn hit_preview(hits: &[KitPreviewHit], x: i32, y: i32) -> Option<PreviewTarget> {
    hits.iter()
        .find(|hit| {
            let (rx, ry, rw, rh) = hit.rect;
            x >= rx && x < rx + rw && y >= ry && y < ry + rh
        })
        .map(|hit| hit.target)
}

/// Resultado del dibujo: filas editables y figuras giratorias.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KitHits {
    pub rows: Vec<KitHit>,
    pub previews: Vec<KitPreviewHit>,
}

/// Camiseta simple (torso y mangas) del color dado.
fn draw_jersey(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: Color,
    outline: Color,
) {
    let sleeve = (w / 5).max(3);
    let arm_h = (h / 3).max(3);
    let arm_y = y + (h - arm_h) / 3;
    fb.fill_rounded_rect(x, arm_y, sleeve, arm_h, 2, color.shade(0.82));
    fb.fill_rounded_rect(x + w - sleeve, arm_y, sleeve, arm_h, 2, color.shade(0.82));
    fb.fill_rounded_rect(x + sleeve / 2, y, w - sleeve, h, 4, color);
    fb.draw_rect(x + sleeve / 2, y, w - sleeve, h, outline);
    // Cuello.
    fb.fill_rect(x + w / 2 - 4, y, 8, 4, outline);
}

/// Opciones de color de una fila para la tira de muestras (vacía si la fila no
/// elige color).
fn row_palette(state: &KitSetupState, world: &World, row: KitRow) -> Vec<(&'static str, Rgb)> {
    let candidates = match row {
        KitRow::HomeField => field_candidates(world, state.home),
        KitRow::HomeGoalkeeper => goalkeeper_candidates(world, state.home),
        KitRow::AwayField => field_candidates(world, state.away),
        KitRow::AwayGoalkeeper => goalkeeper_candidates(world, state.away),
        KitRow::RefereeColor => return referee_palette(),
        _ => Vec::new(),
    };
    candidates
        .into_iter()
        .map(|color| (color_name(color), color))
        .collect()
}

/// Color elegido a mano de una fila (`None` = automático).
fn row_choice(state: &KitSetupState, row: KitRow) -> Option<Rgb> {
    match row {
        KitRow::HomeField => state.preferences.home_field,
        KitRow::HomeGoalkeeper => state.preferences.home_goalkeeper,
        KitRow::AwayField => state.preferences.away_field,
        KitRow::AwayGoalkeeper => state.preferences.away_goalkeeper,
        KitRow::RefereeColor => Some(state.preferences.referee_color),
        _ => None,
    }
}

/// Orientación de la malla: el jugador mira hacia +X y la cámara está en
/// (+X, -Y), así que "de frente" es un yaw chico negativo.
const FRONT_YAW: f32 = -0.31;

/// Rasteriza una figura en el recuadro: fondo de cancha, cámara ajustada al
/// alto y giro alrededor del eje vertical.
///
/// Se dibuja en un framebuffer propio y se copia recortado: la figura nunca se
/// sale del recuadro ni pisa el resto de la pantalla.
fn draw_figure_3d(
    fb: &mut Framebuffer,
    (x, y, w, h): (i32, i32, i32, i32),
    mesh: &Mesh3,
    angle: f32,
) {
    if w < 18 || h < 28 {
        return;
    }
    let mut preview = Framebuffer::new(w as usize, h as usize);
    // Fondo de cancha: noche y una franja de pasto con su línea de horizonte.
    preview.clear(Color::rgb(10, 18, 20));
    preview.fill_rect(0, h * 2 / 3, w, h / 3 + 1, Color::rgb(18, 52, 28));
    preview.fill_rect(0, h * 2 / 3, w, 1, Color::rgb(52, 104, 60));
    let mut depth = DepthBuffer::new(w as usize, h as usize);
    // La cámara se ajusta al alto del panel, pero nunca tan cerca como para
    // recortar la figura: en paneles chicos se ve entera, sólo más pequeña.
    let distance = (h as f32 * 0.045 + 0.4).max(3.5);
    let camera = Camera::new(
        Vec3::new(distance, -distance * 0.32, h as f32 * 0.014 + 0.5),
        Vec3::new(0.0, 0.0, 0.92),
        32f32.to_radians(),
    );
    // El ángulo 0 es "de frente"; 90 y 270 son los perfiles y 180 la espalda.
    let yaw = FRONT_YAW + wrap_degrees(angle).to_radians();
    let transform = Transform3::new(Vec3::new(0.0, 0.0, 0.0), yaw, 1.0);
    draw_mesh(
        &mut preview,
        &mut depth,
        &camera,
        mesh,
        &transform,
        &Lighting::default(),
    );
    for py in 0..h {
        for px in 0..w {
            if let Some(color) = preview.get_pixel(px, py) {
                fb.put_pixel(x + px, y + py, color);
            }
        }
    }
}

/// Rig de reposo compartido por las figuras de la vista previa.
fn preview_rig(time: f32) -> PlayerRig {
    let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
    rig_for(
        rb_sim::PlayerPose::Idle,
        &GaitInput {
            speed: 0.4,
            time,
            ..GaitInput::default()
        },
    )
}

/// Jugador (o arquero) con la indumentaria y el físico dados.
///
/// La malla es la del partido: dorsal, nombre en la espalda, franjas, vivos y
/// accesorios se ven desde cualquier perfil.
fn draw_kit_player_3d(
    fb: &mut Framebuffer,
    rect: (i32, i32, i32, i32),
    wear: PlayerKit,
    build: &PlayerBuild,
    angle: f32,
    time: f32,
) {
    let rig = preview_rig(time);
    let mesh = player_mesh_with_kit(
        &rig,
        &wear,
        skin_tone(build.dorsal, 2),
        build,
        PlayerDetail::High,
    );
    draw_figure_3d(fb, rect, &mesh, angle);
}

/// Árbitro con la camiseta elegida (silbato, brazalete y bolsillo incluidos).
fn draw_referee_3d(
    fb: &mut Framebuffer,
    rect: (i32, i32, i32, i32),
    shirt: Color,
    angle: f32,
    time: f32,
) {
    let rig = preview_rig(time);
    let mesh = referee_mesh(&rig, shirt, PlayerDetail::High);
    draw_figure_3d(fb, rect, &mesh, angle);
}

/// Físico de las figuras de equipo: el de campo lleva dorsal y el nombre del
/// equipo en la espalda; el arquero, guantes, manga larga y su propio dorsal.
fn preview_build(team_name: &str, is_keeper: bool) -> PlayerBuild {
    if is_keeper {
        PlayerBuild {
            keeper: true,
            sleeve: 0.85,
            socks: 0.86,
            dorsal: 1,
            name: ShirtName::new("ARQUERO"),
            patch: true,
            sweat: 0.2,
            ..PlayerBuild::neutral()
        }
    } else {
        PlayerBuild {
            dorsal: 10,
            name: ShirtName::new(team_name),
            captain: true,
            patch: true,
            ankle_tape: true,
            sweat: 0.25,
            ..PlayerBuild::neutral()
        }
    }
}

/// Dibuja la pantalla de equipaciones y devuelve las filas y figuras
/// clickeables.
///
/// Todo el contenido se recorta al panel: en ventanas chicas las filas se
/// achican y la validación se muestra en menos líneas, nunca fuera de pantalla.
pub fn draw(
    fb: &mut Framebuffer,
    theme: &Theme,
    world: &World,
    state: &KitSetupState,
    team_names: (&str, &str),
) -> KitHits {
    draw_at(fb, theme, world, state, team_names, 0.0)
}

/// Igual que [`draw`] con el reloj de la pantalla: las vistas previas 3D giran
/// lentamente con el tiempo, salvo las que se giraron a mano.
pub fn draw_at(
    fb: &mut Framebuffer,
    theme: &Theme,
    world: &World,
    state: &KitSetupState,
    team_names: (&str, &str),
    time: f32,
) -> KitHits {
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
    // Qué figura giran las flechas, el stick y el arrastre.
    let active_label = format!("{} (Tab)", state.active_preview().label());
    let active_label = text::truncate(&active_label, (panel_w / 2).max(0), 1);
    text::draw_text(
        fb,
        x + panel_w - 28 - text::text_width(&active_label, 1),
        y + 46,
        &active_label,
        theme.accent,
        1,
    );

    let validation = state.validation(world);
    let inner_x = x + 28;
    let inner_w = panel_w - 56;
    let preview_y = y + 64;
    // Las vistas previas se achican con la ventana para dejar lugar a las filas.
    let team_h = ((panel_h as f32 * 0.17) as i32).clamp(68, 112);
    let referee_h = ((panel_h as f32 * 0.13) as i32).clamp(56, 88);
    let preview_w = (inner_w - 20) / 2;
    let column_w = ((preview_w - 12) / 2).max(1);
    let figure_y = preview_y + 16;
    let figure_h = (team_h - 38).max(0);
    let mut hits = KitHits::default();
    hits.previews.reserve(PreviewTarget::COUNT);
    for (index, name) in [team_names.0, team_names.1].into_iter().enumerate() {
        let px = inner_x + index as i32 * (preview_w + 20);
        fb.fill_rounded_rect(px, preview_y, preview_w, team_h, 8, theme.panel);
        fb.draw_rect(px, preview_y, preview_w, team_h, theme.panel_border);
        let name = text::truncate(name, preview_w - 20, 1);
        text::draw_text(fb, px + 10, preview_y + 5, &name, theme.text, 1);
        let figures = if index == 0 {
            [PreviewTarget::HomeField, PreviewTarget::HomeGoalkeeper]
        } else {
            [PreviewTarget::AwayField, PreviewTarget::AwayGoalkeeper]
        };
        for (slot, target) in figures.into_iter().enumerate() {
            let is_keeper = target.is_goalkeeper();
            let wear = state.wear_of(world, target);
            let cx = px + 6 + slot as i32 * column_w;
            let active = state.active_preview() == target;
            let rect = (cx, figure_y, (column_w - 8).max(0), figure_h);
            if active {
                fb.draw_rect(rect.0 - 1, rect.1 - 1, rect.2 + 2, rect.3 + 2, theme.accent);
            }
            let build = preview_build(&name, is_keeper);
            draw_kit_player_3d(fb, rect, wear, &build, state.angle_of(target, time), time);
            let role = if is_keeper { "ARQ" } else { "CAMPO" };
            let kit_label = format!("{role} {}", color_name(rgb_of(wear.shirt)));
            text::draw_text(
                fb,
                cx,
                preview_y + team_h - 21,
                &text::truncate(&kit_label, column_w - 8, 1),
                theme.dim,
                1,
            );
            let angle = state.angle_of(target, time);
            let mode = if state.is_manual(target) { "M" } else { "A" };
            let angle_text = format!("{} {}", angle_label(angle), mode);
            text::draw_text(
                fb,
                cx,
                preview_y + team_h - 10,
                &text::truncate(&angle_text, column_w - 8, 1),
                if active { theme.accent } else { theme.dim },
                1,
            );
            hits.previews.push(KitPreviewHit { target, rect });
        }
    }

    // Árbitro: misma rotación manual que las figuras de los equipos pero con
    // su propio ángulo y el color que va a usar en el partido.
    let referee_y = preview_y + team_h + 8;
    let referee_color = state.referee_color(world);
    let referee_active = state.active_preview() == PreviewTarget::Referee;
    fb.fill_rounded_rect(inner_x, referee_y, inner_w, referee_h, 8, theme.panel);
    fb.draw_rect(
        inner_x,
        referee_y,
        inner_w,
        referee_h,
        if referee_active {
            theme.accent
        } else {
            theme.panel_border
        },
    );
    text::draw_text(
        fb,
        inner_x + 10,
        referee_y + 5,
        "ARBITRO",
        if referee_active {
            theme.accent
        } else {
            theme.text
        },
        1,
    );
    let referee_angle = state.angle_of(PreviewTarget::Referee, time);
    let referee_mode = if state.is_manual(PreviewTarget::Referee) {
        "M"
    } else {
        "A"
    };
    let referee_angle_text = format!(
        "{:.0} {} {}",
        referee_angle,
        profile_label(referee_angle),
        referee_mode
    );
    text::draw_text(
        fb,
        inner_x + inner_w - 10 - text::text_width(&referee_angle_text, 1),
        referee_y + 5,
        &referee_angle_text,
        if referee_active {
            theme.accent
        } else {
            theme.dim
        },
        1,
    );
    let swatch_w = 30;
    let swatch_h = (referee_h - 40).clamp(12, 40);
    draw_jersey(
        fb,
        inner_x + 10,
        referee_y + 18,
        swatch_w,
        swatch_h,
        render_rgb(referee_color),
        theme.panel_border,
    );
    let figure_x = inner_x + 10 + swatch_w + 8;
    let referee_figure = (
        figure_x,
        referee_y + 16,
        (inner_w - (figure_x - inner_x) - 10).max(0),
        (referee_h - 30).max(0),
    );
    if referee_active {
        fb.draw_rect(
            referee_figure.0 - 1,
            referee_figure.1 - 1,
            referee_figure.2 + 2,
            referee_figure.3 + 2,
            theme.accent,
        );
    }
    draw_referee_3d(
        fb,
        referee_figure,
        render_rgb(referee_color),
        referee_angle,
        time,
    );
    let referee_label = format!(
        "{} - {}",
        color_label(referee_color),
        state.preferences.referee_mode.label()
    );
    text::draw_text(
        fb,
        inner_x + 10,
        referee_y + referee_h - 10,
        &text::truncate(&referee_label, inner_w - 20, 1),
        theme.dim,
        1,
    );
    hits.previews.push(KitPreviewHit {
        target: PreviewTarget::Referee,
        rect: referee_figure,
    });

    // Tira de muestras de la fila elegida: se entiende qué color se está
    // eligiendo, cuál está puesto y cuántas opciones hay.
    let current_row = state.current();
    let palette = row_palette(state, world, current_row);
    let strip_y = referee_y + referee_h + 10;
    if !palette.is_empty() {
        let choice = row_choice(state, current_row);
        let selected = choice
            .and_then(|color| palette.iter().position(|(_, candidate)| *candidate == color));
        let title = match (selected, choice) {
            (Some(index), Some(color)) => format!(
                "{} · {}/{} · {}",
                current_row.label(),
                index + 1,
                palette.len(),
                color_label(color)
            ),
            (_, Some(color)) => format!(
                "{} · {} · {} opciones",
                current_row.label(),
                color_label(color),
                palette.len()
            ),
            _ => format!(
                "{} · automático · {} opciones",
                current_row.label(),
                palette.len()
            ),
        };
        text::draw_text(
            fb,
            inner_x,
            strip_y,
            &text::truncate(&title, inner_w, 1),
            theme.accent,
            1,
        );
        let swatch_w = 22;
        let swatch_gap = 4;
        let max_swatches = ((inner_w + swatch_gap) / (swatch_w + swatch_gap)).max(1) as usize;
        let start = selected
            .map(|index| {
                index
                    .saturating_sub(max_swatches / 2)
                    .min(palette.len().saturating_sub(max_swatches))
            })
            .unwrap_or(0);
        for (offset, (_, color)) in palette.iter().skip(start).take(max_swatches).enumerate() {
            let sx = inner_x + offset as i32 * (swatch_w + swatch_gap);
            let sy = strip_y + 14;
            fb.fill_rounded_rect(sx, sy, swatch_w, 12, 3, render_rgb(*color));
            if selected == Some(start + offset) {
                fb.draw_rect(sx - 1, sy - 1, swatch_w + 2, 14, theme.text);
            }
        }
    }

    // Filas editables.
    let rows = state.rows();
    let row_y = strip_y + 34;
    let available = (y + panel_h - 92) - row_y;
    let row_h = (available / rows.len().max(1) as i32).clamp(18, 28);
    hits.rows.reserve(rows.len());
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
        hits.rows.push(KitHit {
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
        "Árbitro {} ({}): contraste {:.0} ({})",
        color_label(referee_color),
        state.preferences.referee_mode.label(),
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

    let hint = "W/S fila - A/D opciones - <-/-> gira - Tab figura - R gira solo - arrastra con el mouse - F4/Esc cierra";
    text::draw_text(
        fb,
        x + (panel_w - text::text_width(hint, 1)).max(0) / 2,
        y + panel_h - 24,
        &text::truncate(hint, panel_w - 16, 1),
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
        // Los cuatro colores de camiseta son los mismos que la selección
        // automática; la indumentaria completa (short, medias, patrón) sale de
        // rb-data y por eso no coincide con la derivada sólo del color.
        assert_eq!(
            (
                resolved.home,
                resolved.away,
                resolved.home_goalkeeper,
                resolved.away_goalkeeper
            ),
            (
                auto.home,
                auto.away,
                auto.home_goalkeeper,
                auto.away_goalkeeper
            )
        );
        assert_eq!(resolved.home_wear.shirt, resolved.home);
        assert_eq!(resolved.away_wear.shirt, resolved.away);
        // El short viene del club, no de un derivado del color de camiseta.
        assert_eq!(
            resolved.home_wear.shorts,
            Color::from_hex(&world.team(home).unwrap().kits().home.shorts).unwrap()
        );
    }

    #[test]
    fn manual_colors_override_the_automatic_ones() {
        let (world, home, away) = teams();
        let preferences = KitPreferences {
            home_field: Some(Rgb::new(10, 20, 30)),
            away_goalkeeper: Some(Rgb::new(200, 10, 40)),
            ..KitPreferences::default()
        };
        let resolved = resolve_kits(&world, home, away, &preferences);
        assert_eq!(resolved.home, Color::rgb(10, 20, 30));
        assert_eq!(resolved.away_goalkeeper, Color::rgb(200, 10, 40));
    }

    #[test]
    fn validation_reports_clashes_and_referee_contrast() {
        let (world, home, away) = teams();
        // Las dos camisetas de campo iguales: choque seguro.
        let preferences = KitPreferences {
            home_field: Some(Rgb::RED),
            away_field: Some(Rgb::RED),
            ..KitPreferences::default()
        };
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
        let preferences = KitPreferences {
            home_field: Some(Rgb::new(1, 2, 3)),
            away_goalkeeper: Some(Rgb::new(250, 240, 230)),
            priority: KitPriority::Away,
            referee_mode: RefereeMode::Manual,
            referee_color: Rgb::new(9, 8, 7),
            ..KitPreferences::default()
        };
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
    fn referee_palette_extends_the_engine_one_without_repeats() {
        let palette = referee_palette();
        assert!(palette.len() > rb_sim::kits::REFEREE_KITS.len());
        // Sin colores repetidos y con nombre para cada uno.
        for (index, (name, color)) in palette.iter().enumerate() {
            assert!(!name.is_empty());
            assert!(
                !palette[index + 1..].iter().any(|(_, other)| other == color),
                "color repetido {color:?}"
            );
        }
        // Arranca con el amarillo clásico del motor y suma los extra.
        let classic = rb_sim::kits::REFEREE_KITS[0];
        assert_eq!(palette[0].1, Rgb::new(classic.r, classic.g, classic.b));
        assert!(palette
            .iter()
            .any(|(name, _)| *name == EXTRA_REFEREE_KITS[0].0));
    }

    #[test]
    fn cycling_the_referee_reaches_the_extra_kits() {
        let (world, home, away) = teams();
        let mut state = KitSetupState::new(KitPreferences::default(), home, away);
        state.set_cursor(KitRow::RefereeMode);
        state.cycle(&world, 1);
        state.set_cursor(KitRow::RefereeColor);
        let mut reached_extra = false;
        for _ in 0..referee_palette().len() {
            state.cycle(&world, 1);
            let color = state.preferences.referee_color;
            if !rb_sim::kits::REFEREE_KITS
                .iter()
                .any(|candidate| Rgb::new(candidate.r, candidate.g, candidate.b) == color)
            {
                reached_extra = true;
                break;
            }
        }
        assert!(reached_extra, "la paleta ampliada no se alcanza");
    }

    #[test]
    fn colors_have_human_names() {
        assert_eq!(color_name(Rgb::RED), "Rojo");
        assert_eq!(color_name(Rgb::new(8, 8, 10)), "Negro");
        assert_eq!(color_name(Rgb::new(250, 250, 250)), "Blanco");
        assert_eq!(color_name(Rgb::GREEN), "Verde");
        // La etiqueta junta nombre y hex.
        let label = color_label(Rgb::RED);
        assert!(label.starts_with("Rojo"));
        assert!(label.contains('#'));
    }

    #[test]
    fn palette_rows_show_the_candidates_of_each_color_row() {
        let (world, home, away) = teams();
        let state = KitSetupState::new(KitPreferences::default(), home, away);
        let field = row_palette(&state, &world, KitRow::HomeField);
        assert!(!field.is_empty());
        let primary = Rgb::from_hex(&world.team(home).unwrap().colors.primary).unwrap();
        assert!(field.iter().any(|(_, color)| *color == primary));
        assert_eq!(
            row_palette(&state, &world, KitRow::RefereeColor),
            referee_palette()
        );
        // Filas que no eligen color no tienen muestras.
        assert!(row_palette(&state, &world, KitRow::Priority).is_empty());
        assert_eq!(row_choice(&state, KitRow::HomeField), None);
        assert_eq!(
            row_choice(&state, KitRow::RefereeColor),
            Some(state.preferences.referee_color)
        );
    }

    #[test]
    fn drawing_fits_inside_the_framebuffer_and_returns_row_hits() {
        let (world, home, away) = teams();
        let state = KitSetupState::new(KitPreferences::default(), home, away);
        let theme = Theme::default();
        let mut fb = Framebuffer::new(1280, 720);
        let hits = draw(&mut fb, &theme, &world, &state, ("Local", "Visitante"));
        assert!(!hits.rows.is_empty());
        assert_eq!(hits.previews.len(), PreviewTarget::COUNT);
        for hit in &hits.rows {
            let (x, y, w, h) = hit.rect;
            assert!(x >= 0 && y >= 0 && x + w <= fb.width() as i32 && y + h <= fb.height() as i32);
        }
        for hit in &hits.previews {
            let (x, y, w, h) = hit.rect;
            assert!(w > 0 && h > 0, "figura sin superficie: {hit:?}");
            assert!(x >= 0 && y >= 0 && x + w <= fb.width() as i32 && y + h <= fb.height() as i32);
        }
        // En una ventana chica también entra todo.
        let mut small = Framebuffer::new(640, 480);
        let hits = draw(&mut small, &theme, &world, &state, ("Local", "Visitante"));
        for hit in &hits.rows {
            let (x, y, w, h) = hit.rect;
            assert!(x >= 0 && y >= 0 && x + w <= 640 && y + h <= 480);
        }
        for hit in &hits.previews {
            let (x, y, w, h) = hit.rect;
            assert!(x >= 0 && y >= 0 && x + w <= 640 && y + h <= 480);
        }
    }

    /// La vista previa 3D dibuja un jugador con el kit elegido y gira con el
    /// reloj: el mismo tiempo da el mismo cuadro y otro tiempo cambia la figura.
    #[test]
    fn kit_preview_3d_rotates_with_time_inside_the_panel() {
        let (world, home, away) = teams();
        let state = KitSetupState::new(KitPreferences::default(), home, away);
        let theme = Theme::default();
        let render = |time: f32| {
            let mut fb = Framebuffer::new(1280, 720);
            let _ = draw_at(
                &mut fb,
                &theme,
                &world,
                &state,
                ("Local", "Visitante"),
                time,
            );
            fb.pixels().to_vec()
        };
        let a = render(0.6);
        assert_eq!(a, render(0.6), "la vista previa no es determinista");
        assert_ne!(a, render(2.4), "la figura no gira con el reloj");
        // Ocupa una parte del cuadro, no lo pinta entero.
        let painted = a.iter().filter(|p| **p != 0).count();
        assert!(painted > 0 && painted < a.len());
    }

    #[test]
    fn active_preferences_are_thread_local_state() {
        set_active_preferences(KitPreferences::default());
        assert_eq!(active_preferences(), KitPreferences::default());
        let changed = KitPreferences {
            referee_mode: RefereeMode::Manual,
            ..KitPreferences::default()
        };
        set_active_preferences(changed);
        assert_eq!(active_preferences(), changed);
        set_active_preferences(KitPreferences::default());
    }

    #[test]
    fn manual_rotation_moves_the_active_angle_and_wraps() {
        let (_, home, away) = teams();
        let mut state = KitSetupState::new(KitPreferences::default(), home, away);
        let time = 4.0;
        let before = state.angle_of(PreviewTarget::HomeField, time);
        state.rotate_active(30.0, time);
        assert!(state.is_manual(PreviewTarget::HomeField));
        let after = state.angle_of(PreviewTarget::HomeField, time);
        assert!((wrap_degrees(before + 30.0) - after).abs() < 1e-3);
        // Acotado 0..360 también girando hacia atrás de 0.
        state.rotate_active(-120.0, time);
        let angle = state.angle_of(PreviewTarget::HomeField, time);
        assert!((0.0..360.0).contains(&angle), "ángulo fuera de rango: {angle}");
        // Girar una figura no toca a las demás.
        let other = state.angle_of(PreviewTarget::AwayField, time);
        state.cycle_preview(1);
        assert_eq!(state.active_preview(), PreviewTarget::HomeGoalkeeper);
        state.rotate_active(10.0, time);
        assert_eq!(state.angle_of(PreviewTarget::AwayField, time), other);
        assert!(!state.is_manual(PreviewTarget::AwayField));
    }

    #[test]
    fn automatic_rotation_pauses_after_a_manual_turn_and_resumes() {
        let (_, home, away) = teams();
        let mut state = KitSetupState::new(KitPreferences::default(), home, away);
        let (t1, t2) = (1.0, 7.0);
        assert_ne!(
            state.angle_of(PreviewTarget::HomeField, t1),
            state.angle_of(PreviewTarget::HomeField, t2)
        );
        state.rotate_preview(PreviewTarget::HomeField, 25.0, t1);
        assert_eq!(
            state.angle_of(PreviewTarget::HomeField, t1),
            state.angle_of(PreviewTarget::HomeField, t2),
            "el giro automático no se pausó"
        );
        state.resume_auto(PreviewTarget::HomeField);
        assert_ne!(
            state.angle_of(PreviewTarget::HomeField, t1),
            state.angle_of(PreviewTarget::HomeField, t2)
        );
        // R (resume_auto_all) devuelve todas al reloj.
        state.rotate_active(20.0, t1);
        state.resume_auto_all();
        for target in PreviewTarget::ALL {
            assert!(!state.is_manual(target));
        }
    }

    #[test]
    fn goalkeeper_uses_the_resolved_keeper_kit_not_the_field_one() {
        let (world, home, away) = teams();
        let state = KitSetupState::new(KitPreferences::default(), home, away);
        let colors = state.resolved_kits(&world);
        assert_eq!(
            state.wear_of(&world, PreviewTarget::HomeField).shirt,
            colors.home
        );
        assert_eq!(
            state.wear_of(&world, PreviewTarget::HomeGoalkeeper).shirt,
            colors.home_goalkeeper
        );
        assert_eq!(
            state.wear_of(&world, PreviewTarget::AwayGoalkeeper).shirt,
            colors.away_goalkeeper
        );
        if colors.home_goalkeeper != colors.home {
            assert_ne!(
                state.wear_of(&world, PreviewTarget::HomeGoalkeeper).shirt,
                state.wear_of(&world, PreviewTarget::HomeField).shirt,
                "el arquero se está dibujando con el color de campo"
            );
        }
        // Una preferencia manual del arquero también llega a la figura.
        let preferences = KitPreferences {
            home_goalkeeper: Some(Rgb::new(3, 4, 5)),
            ..KitPreferences::default()
        };
        let state = KitSetupState::new(preferences, home, away);
        assert_eq!(
            state.wear_of(&world, PreviewTarget::HomeGoalkeeper).shirt,
            Color::rgb(3, 4, 5)
        );
    }

    #[test]
    fn referee_preview_uses_the_chosen_color_or_the_engine_pick() {
        let (world, home, away) = teams();
        let mut state = KitSetupState::new(KitPreferences::default(), home, away);
        // Automático: el mismo color que elegiría el motor para las cuatro
        // camisetas que están en cancha.
        let expected = rb_sim::kits::referee_kit(&on_pitch_rgb(&state.resolved_kits(&world)));
        assert_eq!(
            state.referee_color(&world),
            Rgb::new(expected.r, expected.g, expected.b)
        );
        // Manual: manda el color elegido.
        state.preferences.referee_mode = RefereeMode::Manual;
        state.preferences.referee_color = Rgb::new(12, 200, 34);
        assert_eq!(state.referee_color(&world), Rgb::new(12, 200, 34));
        let wear = state.wear_of(&world, PreviewTarget::Referee);
        assert_eq!(wear.shirt, Color::rgb(12, 200, 34));
        assert!(!wear.number, "el árbitro no lleva dorsal");
    }

    #[test]
    fn profile_labels_follow_the_angle() {
        assert_eq!(profile_label(0.0), "FRENTE");
        assert_eq!(profile_label(44.0), "FRENTE");
        assert_eq!(profile_label(90.0), "PERFIL");
        assert_eq!(profile_label(180.0), "ESPALDA");
        assert_eq!(profile_label(270.0), "PERFIL");
        assert_eq!(profile_label(359.0), "FRENTE");
        assert_eq!(profile_label(-90.0), "PERFIL");
        assert_eq!(angle_label(123.4), "123 PERFIL");
    }

    #[test]
    fn preview_hits_cover_the_five_figures() {
        let (world, home, away) = teams();
        let state = KitSetupState::new(KitPreferences::default(), home, away);
        let theme = Theme::default();
        let mut fb = Framebuffer::new(1280, 720);
        let hits = draw(&mut fb, &theme, &world, &state, ("Local", "Visitante"));
        for target in PreviewTarget::ALL {
            assert!(
                hits.previews.iter().any(|hit| hit.target == target),
                "falta la figura {target:?}"
            );
        }
        // El centro de cada figura la identifica a ella (y no a una vecina).
        for hit in &hits.previews {
            let (x, y, w, h) = hit.rect;
            assert_eq!(
                hit_preview(&hits.previews, x + w / 2, y + h / 2),
                Some(hit.target)
            );
        }
    }

    /// El árbitro dibujado cambia con el color elegido y el cuadro es
    /// determinista para el mismo estado y tiempo.
    #[test]
    fn referee_figure_changes_with_the_chosen_color() {
        let (world, home, away) = teams();
        let theme = Theme::default();
        let render = |color: Rgb| {
            let preferences = KitPreferences {
                referee_mode: RefereeMode::Manual,
                referee_color: color,
                ..KitPreferences::default()
            };
            let state = KitSetupState::new(preferences, home, away);
            let mut fb = Framebuffer::new(1280, 720);
            let _ = draw_at(&mut fb, &theme, &world, &state, ("Local", "Visitante"), 1.0);
            fb.pixels().to_vec()
        };
        let yellow = render(Rgb::new(242, 208, 48));
        let blue = render(Rgb::new(20, 40, 200));
        assert_ne!(yellow, blue, "el árbitro no usa el color elegido");
        assert_eq!(blue, render(Rgb::new(20, 40, 200)), "cuadro no determinista");
    }
}
