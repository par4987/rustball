//! Editor de formación con tres contextos (inicio, con pelota, sin pelota).
//!
//! Es la lógica pura que comparten el dibujo y las entradas (teclado, mouse y
//! gamepad) del editor de formaciones estilo PES:
//!
//! - [`FormationEditor`]: borrador de la formación, contexto y puesto elegido,
//!   arrastre del mouse, validación y guardado/cancelación.
//! - [`FormationEditorLayout`]: rectángulos en pantalla de la cancha, los
//!   tokens, las pestañas de contexto, los presets y los botones. El dibujo y el
//!   hit-test del mouse usan el mismo layout.
//! - [`FormationInput`]: acciones abstractas de teclado/gamepad para probar la
//!   navegación sin abrir ventana.
//!
//! La cancha se dibuja en vertical: el arco propio queda abajo y el rival
//! arriba. Los puestos usan las coordenadas de [`rb_data::Formation`]: `x` = 0
//! arco propio .. 1 arco rival, `y` = 0 banda izquierda .. 1 derecha.
//!
//! # Controles (mapeo sugerido)
//!
//! | Entrada | Acción |
//! |---|---|
//! | Flechas / stick / D-pad | Mover el puesto elegido |
//! | Tab / Q-E | Cambiar de contexto |
//! | [ ] o LB/RB | Puesto anterior/siguiente |
//! | R / T | Cambiar el puesto táctico (GK, CB, …, CF) |
//! | 1-6 o botones de preset | Aplicar preset a los tres contextos |
//! | Enter / A | Guardar |
//! | Esc / B | Cancelar |
//! | Mouse | Clic en token/pestaña/preset/botón y arrastre de tokens |
//!
//! Al mover un token, la zona de la cancha sugiere un puesto: se muestra en el
//! mensaje del editor pero no se aplica sola. `R` aplica el puesto siguiente y
//! `T` el anterior.

use rb_core::math::{Rect, Vec2};
use rb_data::{Formation, FormationContext, FormationSlot, Position, TeamId, World};

use crate::lineup::formation_of;

// ---------------------------------------------------------------------------
// Constantes
// ---------------------------------------------------------------------------

/// Alto del encabezado de la pantalla (barra de título + pestañas).
pub const HEADER_HEIGHT: i32 = 96;
/// Alto de la barra de ayuda del pie.
pub const FOOTER_HEIGHT: i32 = 34;
/// Margen exterior de la pantalla.
pub const SCREEN_MARGIN: i32 = 20;
/// Lado del token de un puesto en la cancha.
pub const TOKEN_SIZE: i32 = 38;
/// Alto de una pestaña de contexto.
pub const TAB_HEIGHT: i32 = 28;
/// Alto de un chip de preset.
pub const PRESET_HEIGHT: i32 = 24;
/// Alto de los botones de guardar/cancelar.
pub const BUTTON_HEIGHT: i32 = 30;
/// Ancho mínimo con el que se calcula el layout.
pub const MIN_WIDTH: i32 = 560;
/// Alto mínimo con el que se calcula el layout.
pub const MIN_HEIGHT: i32 = 320;
/// Paso de un movimiento con teclado/gamepad.
pub const MOVE_STEP: f32 = 0.02;
/// Radio de selección de un token con el mouse (coordenadas normalizadas).
pub const PICK_RADIUS: f32 = 0.08;

fn area(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(
        Vec2::new(x as f32, y as f32),
        Vec2::new((x + w.max(0)) as f32, (y + h.max(0)) as f32),
    )
}

fn wrap_index(index: i32, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    index.rem_euclid(len as i32) as usize
}

// ---------------------------------------------------------------------------
// Entradas y resultados
// ---------------------------------------------------------------------------

/// Acciones abstractas de teclado/gamepad del editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormationInput {
    /// Mueve el puesto hacia el arco rival.
    Up,
    /// Mueve el puesto hacia el arco propio.
    Down,
    /// Mueve el puesto hacia la banda izquierda.
    Left,
    /// Mueve el puesto hacia la banda derecha.
    Right,
    /// Elige el puesto siguiente.
    NextSlot,
    /// Elige el puesto anterior.
    PrevSlot,
    /// Cambia el puesto táctico del slot elegido al siguiente (GK → CB → … → CF).
    NextPosition,
    /// Cambia el puesto táctico del slot elegido al anterior.
    PrevPosition,
    /// Cambia a la pestaña siguiente (inicio → con pelota → sin pelota).
    NextContext,
    /// Cambia a la pestaña anterior.
    PrevContext,
    /// Aplica el preset siguiente a los tres contextos.
    NextPreset,
    /// Aplica el preset anterior a los tres contextos.
    PrevPreset,
    /// Pide guardar (el llamador decide cómo persistir).
    Save,
    /// Pide cancelar y descartar el borrador.
    Cancel,
}

/// Resultado de una entrada o clic sobre el editor.
#[derive(Debug, Clone, PartialEq)]
pub enum FormationOutcome {
    /// No pasó nada.
    None,
    /// Se eligió un puesto.
    Selected(usize),
    /// Se movió o se cambió el puesto táctico de un slot del contexto.
    Moved {
        context: FormationContext,
        slot: usize,
    },
    /// La acción no se pudo aplicar (borde de cancha, sin puestos, etc.).
    Blocked(String),
    /// Cambió el contexto activo.
    ContextChanged(FormationContext),
    /// Se aplicó un preset a los tres contextos.
    PresetApplied(String),
    /// El llamador debe guardar.
    SaveRequested,
    /// El llamador debe descartar.
    CancelRequested,
}

/// Zona interactiva del editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormationHit {
    Token(usize),
    Tab(FormationContext),
    Preset(usize),
    Save,
    Cancel,
}

// ---------------------------------------------------------------------------
// Estado del editor
// ---------------------------------------------------------------------------

/// Editor de la formación de un equipo con tres contextos.
///
/// Mantiene `original` (lo que hay en el mundo) y `draft` (el borrador que se
/// edita). Guardar escribe el borrador en el equipo; cancelar lo descarta.
#[derive(Debug, Clone, PartialEq)]
pub struct FormationEditor {
    team: Option<TeamId>,
    original: Formation,
    draft: Formation,
    context: FormationContext,
    selected: usize,
    dragging: Option<usize>,
    message: Option<String>,
}

impl FormationEditor {
    /// Editor sobre una formación suelta (sin equipo asociado).
    pub fn new(formation: Formation) -> Self {
        Self {
            team: None,
            original: formation.clone(),
            draft: formation,
            context: FormationContext::Kickoff,
            selected: 0,
            dragging: None,
            message: None,
        }
    }

    /// Editor de la formación actual de un equipo. Si la formación del equipo
    /// está incompleta se usa el preset 4-3-3, igual que el editor de la app.
    pub fn for_team(world: &World, team: TeamId) -> Self {
        let formation = formation_of(world, team);
        let mut editor = Self::new(formation);
        editor.team = Some(team);
        editor
    }

    pub fn team(&self) -> Option<TeamId> {
        self.team
    }

    /// Formación tal como estaba al abrir el editor.
    pub fn original(&self) -> &Formation {
        &self.original
    }

    /// Borrador actual.
    pub fn formation(&self) -> &Formation {
        &self.draft
    }

    pub fn context(&self) -> FormationContext {
        self.context
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Puestos del contexto activo (con respaldo a la base).
    pub fn slots(&self) -> &[FormationSlot] {
        self.draft.context_slots(self.context)
    }

    pub fn selected_slot(&self) -> Option<&FormationSlot> {
        self.slots().get(self.selected)
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// `true` si el borrador difiere de la formación original.
    pub fn is_dirty(&self) -> bool {
        self.draft != self.original
    }

    /// Elige un puesto del contexto activo.
    pub fn select(&mut self, index: usize) -> bool {
        if index < self.slots().len() {
            self.selected = index;
            true
        } else {
            false
        }
    }

    /// Cambia de contexto y ajusta el puesto elegido. Devuelve `true` si cambió.
    pub fn set_context(&mut self, context: FormationContext) -> bool {
        if self.context == context {
            return false;
        }
        self.context = context;
        self.dragging = None;
        self.selected = self.selected.min(self.slots().len().saturating_sub(1));
        true
    }

    /// Rota el contexto activo (`direction` positivo = siguiente).
    pub fn cycle_context(&mut self, direction: i32) -> FormationContext {
        let context = if direction >= 0 {
            self.context.next()
        } else {
            self.context.prev()
        };
        self.set_context(context);
        self.context
    }

    /// Etiqueta de la pestaña: `Inicio`, `Con pelota *` si tiene variante.
    pub fn context_label(&self, context: FormationContext) -> String {
        let base = context.label();
        if self.draft.has_context_override(context) {
            format!("{base} *")
        } else {
            base.to_string()
        }
    }

    /// Aplica un preset a los tres contextos. `false` si no existe.
    pub fn apply_preset(&mut self, name: &str) -> bool {
        if !self.draft.set_preset(name) {
            self.message = Some(format!("preset desconocido: {name}"));
            return false;
        }
        self.selected = self.selected.min(self.slots().len().saturating_sub(1));
        self.dragging = None;
        self.message = Some(format!("preset aplicado: {name}"));
        true
    }

    /// Aplica el preset siguiente/anterior al actual. Devuelve su nombre.
    pub fn cycle_preset(&mut self, direction: i32) -> Option<String> {
        let names = Formation::preset_names();
        if names.is_empty() {
            return None;
        }
        let current = names
            .iter()
            .position(|name| *name == self.draft.name)
            .unwrap_or(0) as i32;
        let index = wrap_index(current + direction.signum(), names.len());
        let name = names[index];
        self.apply_preset(name).then(|| name.to_string())
    }

    /// Mueve el puesto elegido del contexto activo, acotado a la cancha.
    pub fn move_selected(&mut self, dx: f32, dy: f32) -> FormationOutcome {
        let context = self.context;
        let Some(before) = self.draft.slot(context, self.selected).cloned() else {
            return FormationOutcome::Blocked("no hay puesto elegido".into());
        };
        let Some((x, y)) = self.draft.move_slot(context, self.selected, dx, dy) else {
            return FormationOutcome::Blocked("no hay puesto elegido".into());
        };
        if (x - before.x).abs() <= f32::EPSILON && (y - before.y).abs() <= f32::EPSILON {
            self.message = Some("el puesto ya está en el borde de la cancha".into());
            return FormationOutcome::Blocked("el puesto ya está en el borde".into());
        }
        // La zona sólo sugiere: el puesto no cambia solo al mover el token.
        let suggested = Self::suggest_position(x, y);
        self.message = (suggested != before.position)
            .then(|| format!("sugerencia por zona: {} (R la aplica)", suggested.short()));
        FormationOutcome::Moved {
            context,
            slot: self.selected,
        }
    }

    /// Coloca el puesto elegido en coordenadas normalizadas de la cancha.
    pub fn place_selected(&mut self, x: f32, y: f32) -> FormationOutcome {
        let context = self.context;
        match self.draft.place_slot(context, self.selected, x, y) {
            Some(_) => FormationOutcome::Moved {
                context,
                slot: self.selected,
            },
            None => FormationOutcome::Blocked("no hay puesto elegido".into()),
        }
    }

    // -----------------------------------------------------------------------
    // Puesto táctico de un slot
    // -----------------------------------------------------------------------

    /// Puesto táctico del slot `index` de `context`.
    pub fn position_at(&self, context: FormationContext, index: usize) -> Option<Position> {
        self.draft
            .context_slots(context)
            .get(index)
            .map(|slot| slot.position)
    }

    /// Puesto táctico del slot elegido en el contexto activo.
    pub fn selected_position(&self) -> Option<Position> {
        self.position_at(self.context, self.selected)
    }

    /// Anclas de cada puesto en la cancha normalizada (para sugerir por zona).
    const POSITION_ANCHORS: [(Position, f32, f32); 13] = [
        (Position::Gk, 0.04, 0.50),
        (Position::Cb, 0.22, 0.50),
        (Position::Lb, 0.22, 0.14),
        (Position::Rb, 0.22, 0.86),
        (Position::Dmf, 0.40, 0.50),
        (Position::Cmf, 0.50, 0.50),
        (Position::Lmf, 0.46, 0.14),
        (Position::Rmf, 0.46, 0.86),
        (Position::Amf, 0.58, 0.50),
        (Position::Lwf, 0.72, 0.12),
        (Position::Rwf, 0.72, 0.88),
        (Position::Ss, 0.80, 0.50),
        (Position::Cf, 0.92, 0.50),
    ];

    /// Puesto sugerido para una coordenada normalizada de la cancha.
    ///
    /// Es una heurística por zona (el ancla más cercana): sólo sugiere, nunca
    /// cambia la formación. Coordenadas no finitas se tratan como el centro.
    pub fn suggest_position(x: f32, y: f32) -> Position {
        let x = if x.is_finite() {
            x.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let y = if y.is_finite() {
            y.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let mut best = (Position::Cmf, f32::INFINITY);
        for (position, ax, ay) in Self::POSITION_ANCHORS {
            let distance = (x - ax).powi(2) + (y - ay).powi(2);
            if distance < best.1 {
                best = (position, distance);
            }
        }
        best.0
    }

    /// Puesto sugerido para el slot elegido según su coordenada actual.
    pub fn suggested_position(&self) -> Option<Position> {
        self.selected_slot()
            .map(|slot| Self::suggest_position(slot.x, slot.y))
    }

    /// Cambia el puesto táctico del slot elegido en el contexto activo.
    ///
    /// Si se asigna `GK` y otro slot ya era arquero, ese arquero anterior toma
    /// el puesto que tenía el slot editado: nunca quedan dos arqueros. El
    /// contexto se materializa si todavía usaba la alineación base.
    pub fn set_slot_position(&mut self, position: Position) -> FormationOutcome {
        let context = self.context;
        let index = self.selected;
        let Some(previous) = self.position_at(context, index) else {
            return FormationOutcome::Blocked("no hay puesto elegido".into());
        };
        if previous == position {
            return FormationOutcome::None;
        }
        let mut demoted = None;
        {
            let slots = self.draft.context_slots_mut(context);
            if position.is_goalkeeper() {
                if let Some(other) = slots.iter().position(|slot| slot.position.is_goalkeeper()) {
                    slots[other].position = previous;
                    demoted = Some(other);
                }
            }
            slots[index].position = position;
        }
        self.message = Some(match demoted {
            Some(other) => format!(
                "puesto {}: {} · el arquero anterior (#{}) pasó a {}",
                index + 1,
                position.short(),
                other + 1,
                previous.short()
            ),
            None => format!("puesto {}: {}", index + 1, position.short()),
        });
        FormationOutcome::Moved {
            context,
            slot: index,
        }
    }

    /// Rota el puesto del slot elegido por [`Position::ALL`].
    ///
    /// `direction` negativo va hacia atrás. Devuelve el resultado del cambio.
    pub fn cycle_position(&mut self, direction: i32) -> FormationOutcome {
        let Some(current) = self.selected_position() else {
            return FormationOutcome::Blocked("no hay puesto elegido".into());
        };
        let all = Position::ALL;
        let index = all
            .iter()
            .position(|position| *position == current)
            .unwrap_or(0) as i32;
        let step = if direction < 0 { -1 } else { 1 };
        let next = all[(index + step).rem_euclid(all.len() as i32) as usize];
        self.set_slot_position(next)
    }

    /// Procesa una acción de teclado/gamepad.
    pub fn input(&mut self, input: FormationInput) -> FormationOutcome {
        match input {
            // En la cancha vertical, "arriba" es hacia el arco rival (+x).
            FormationInput::Up => self.move_selected(MOVE_STEP, 0.0),
            FormationInput::Down => self.move_selected(-MOVE_STEP, 0.0),
            FormationInput::Left => self.move_selected(0.0, -MOVE_STEP),
            FormationInput::Right => self.move_selected(0.0, MOVE_STEP),
            FormationInput::NextSlot => {
                let len = self.slots().len();
                if len == 0 {
                    return FormationOutcome::Blocked("la formación no tiene puestos".into());
                }
                self.select((self.selected + 1) % len);
                FormationOutcome::Selected(self.selected)
            }
            FormationInput::PrevSlot => {
                let len = self.slots().len();
                if len == 0 {
                    return FormationOutcome::Blocked("la formación no tiene puestos".into());
                }
                self.select((self.selected + len - 1) % len);
                FormationOutcome::Selected(self.selected)
            }
            FormationInput::NextPosition => self.cycle_position(1),
            FormationInput::PrevPosition => self.cycle_position(-1),
            FormationInput::NextContext => {
                let context = self.cycle_context(1);
                FormationOutcome::ContextChanged(context)
            }
            FormationInput::PrevContext => {
                let context = self.cycle_context(-1);
                FormationOutcome::ContextChanged(context)
            }
            FormationInput::NextPreset => match self.cycle_preset(1) {
                Some(name) => FormationOutcome::PresetApplied(name),
                None => FormationOutcome::Blocked("no hay presets".into()),
            },
            FormationInput::PrevPreset => match self.cycle_preset(-1) {
                Some(name) => FormationOutcome::PresetApplied(name),
                None => FormationOutcome::Blocked("no hay presets".into()),
            },
            FormationInput::Save => FormationOutcome::SaveRequested,
            FormationInput::Cancel => FormationOutcome::CancelRequested,
        }
    }

    /// Clic sobre una zona interactiva del layout.
    pub fn click(&mut self, hit: FormationHit) -> FormationOutcome {
        match hit {
            FormationHit::Token(index) => {
                self.select(index);
                FormationOutcome::Selected(self.selected)
            }
            FormationHit::Tab(context) => {
                self.set_context(context);
                FormationOutcome::ContextChanged(self.context)
            }
            FormationHit::Preset(index) => {
                let Some(name) = Formation::preset_names().get(index).copied() else {
                    return FormationOutcome::Blocked("preset inexistente".into());
                };
                if self.apply_preset(name) {
                    FormationOutcome::PresetApplied(name.to_string())
                } else {
                    FormationOutcome::Blocked(format!("preset desconocido: {name}"))
                }
            }
            FormationHit::Save => FormationOutcome::SaveRequested,
            FormationHit::Cancel => FormationOutcome::CancelRequested,
        }
    }

    /// Arrastra el puesto que está en `(x, y)` (píxeles). Devuelve su índice.
    pub fn begin_drag(&mut self, layout: &FormationEditorLayout, x: i32, y: i32) -> Option<usize> {
        match layout.hit(x, y) {
            Some(FormationHit::Token(index)) => {
                self.select(index);
                self.dragging = Some(index);
                Some(index)
            }
            Some(hit) => {
                self.click(hit);
                None
            }
            None => None,
        }
    }

    /// Lleva el puesto arrastrado a `(x, y)` (píxeles de la cancha).
    pub fn drag_to(&mut self, layout: &FormationEditorLayout, x: i32, y: i32) -> FormationOutcome {
        let Some(index) = self.dragging else {
            return FormationOutcome::None;
        };
        self.selected = index;
        let (nx, ny) = layout.pitch_fraction(x, y);
        self.place_selected(nx, ny)
    }

    /// Suelta el token arrastrado.
    pub fn end_drag(&mut self) -> bool {
        self.dragging.take().is_some()
    }

    /// Problemas del contexto activo.
    pub fn issues(&self) -> Vec<String> {
        self.draft.validate_context(self.context)
    }

    /// Problemas de todos los contextos guardados.
    pub fn all_issues(&self) -> Vec<(FormationContext, String)> {
        self.draft.validate_all()
    }

    /// `true` si los tres contextos son válidos.
    pub fn is_valid(&self) -> bool {
        self.draft.is_valid()
    }

    /// `true` si se puede guardar (formación válida).
    pub fn can_save(&self) -> bool {
        self.is_valid()
    }

    /// Guarda el borrador en la formación del equipo asociado.
    pub fn save(&mut self, world: &mut World) -> bool {
        match self.team {
            Some(team) => self.save_to(world, team),
            None => {
                self.message = Some("el editor no tiene equipo asociado".into());
                false
            }
        }
    }

    /// Guarda el borrador en `team` (y asocia el editor a ese equipo).
    pub fn save_to(&mut self, world: &mut World, team: TeamId) -> bool {
        if !self.is_valid() {
            self.message = Some("no se puede guardar: revisá los puestos marcados".into());
            return false;
        }
        self.draft.prune_contexts();
        let Some(team_data) = world.team_mut(team) else {
            self.message = Some("el equipo no existe".into());
            return false;
        };
        team_data.tactics.formation = self.draft.clone();
        self.team = Some(team);
        self.original = self.draft.clone();
        self.message = Some("formación guardada".into());
        true
    }

    /// Descarta el borrador y vuelve a la formación original.
    pub fn cancel(&mut self) -> Formation {
        self.draft = self.original.clone();
        self.dragging = None;
        self.selected = self.selected.min(self.slots().len().saturating_sub(1));
        self.message = Some("cambios descartados".into());
        self.draft.clone()
    }

    /// Resumen de una línea para la UI.
    pub fn summary(&self) -> String {
        let validity = if self.is_valid() {
            "válida"
        } else {
            "con errores"
        };
        let position = self
            .selected_position()
            .map(|position| position.short())
            .unwrap_or("-");
        format!(
            "{} · {} · puesto {}/{} ({position}) · {validity}",
            self.draft.name,
            self.context.label(),
            (self.selected + 1).min(self.slots().len().max(1)),
            self.slots().len(),
        )
    }

    /// Ayuda breve de controles.
    pub fn help_lines(&self) -> Vec<&'static str> {
        vec![
            "Flechas/Stick: mover el puesto",
            "R / T: cambiar el puesto (GK..CF)",
            "Tab/Q-E: cambiar de contexto",
            "[ ]/LB-RB: elegir puesto",
            "1-6: preset · Enter/A: guardar · Esc/B: cancelar",
            "Mouse: clic y arrastre de tokens",
        ]
    }
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

/// Posiciones en pantalla del editor para un tamaño lógico dado.
#[derive(Debug, Clone, PartialEq)]
pub struct FormationEditorLayout {
    pub screen: Rect,
    pub pitch: Rect,
    pub tabs: Vec<(FormationContext, Rect)>,
    pub tokens: Vec<Rect>,
    pub presets: Vec<(String, Rect)>,
    pub save: Rect,
    pub cancel: Rect,
}

impl FormationEditorLayout {
    /// Calcula el layout para un tamaño lógico y el estado actual.
    pub fn new(width: i32, height: i32, editor: &FormationEditor) -> Self {
        let width = width.max(MIN_WIDTH);
        let height = height.max(MIN_HEIGHT);
        let screen = area(0, 0, width, height);

        // Pestañas de contexto arriba, a todo el ancho.
        let tab_gap = 8;
        let tab_width = (width - SCREEN_MARGIN * 2 - tab_gap * 2) / 3;
        let tabs = FormationContext::ALL
            .iter()
            .enumerate()
            .map(|(index, context)| {
                (
                    *context,
                    area(
                        SCREEN_MARGIN + index as i32 * (tab_width + tab_gap),
                        SCREEN_MARGIN,
                        tab_width,
                        TAB_HEIGHT,
                    ),
                )
            })
            .collect();

        let content_top = SCREEN_MARGIN + TAB_HEIGHT + 14;
        let content_h = (height - content_top - FOOTER_HEIGHT - SCREEN_MARGIN).max(180);
        let pitch_w = ((width as f32 * 0.58) as i32).clamp(300, 720);
        let pitch = area(SCREEN_MARGIN, content_top, pitch_w, content_h);

        let panel_x = SCREEN_MARGIN + pitch_w + 16;
        let panel_w = (width - panel_x - SCREEN_MARGIN).max(160);
        let preset_gap = 4;
        let presets: Vec<(String, Rect)> = Formation::preset_names()
            .iter()
            .enumerate()
            .map(|(index, name)| {
                (
                    (*name).to_string(),
                    area(
                        panel_x,
                        content_top + 30 + index as i32 * (PRESET_HEIGHT + preset_gap),
                        panel_w,
                        PRESET_HEIGHT,
                    ),
                )
            })
            .collect();

        let button_gap = 10;
        let button_w = (panel_w - button_gap) / 2;
        let button_y = height - SCREEN_MARGIN - BUTTON_HEIGHT;
        let save = area(panel_x, button_y, button_w, BUTTON_HEIGHT);
        let cancel = area(
            panel_x + button_w + button_gap,
            button_y,
            button_w,
            BUTTON_HEIGHT,
        );

        let tokens = editor
            .slots()
            .iter()
            .map(|slot| token_rect(slot, &pitch))
            .collect();

        Self {
            screen,
            pitch,
            tabs,
            tokens,
            presets,
            save,
            cancel,
        }
    }

    /// Rectángulo de la pestaña de un contexto.
    pub fn tab(&self, context: FormationContext) -> Option<Rect> {
        self.tabs
            .iter()
            .find(|(candidate, _)| *candidate == context)
            .map(|(_, rect)| *rect)
    }

    /// Rectángulo del token de un puesto.
    pub fn token(&self, slot: usize) -> Option<Rect> {
        self.tokens.get(slot).copied()
    }

    /// Centro en pantalla de un puesto (misma transformación que los tokens).
    pub fn slot_center(&self, slot: &FormationSlot) -> Vec2 {
        Vec2::new(
            self.pitch.min.x + slot.y * self.pitch.width(),
            self.pitch.max.y - slot.x * self.pitch.height(),
        )
    }

    /// Convierte píxeles de pantalla a coordenadas normalizadas de la cancha.
    pub fn pitch_fraction(&self, x: i32, y: i32) -> (f32, f32) {
        let nx = ((self.pitch.max.y - y as f32) / self.pitch.height().max(1.0)).clamp(0.0, 1.0);
        let ny = ((x as f32 - self.pitch.min.x) / self.pitch.width().max(1.0)).clamp(0.0, 1.0);
        (nx, ny)
    }

    /// Hit-test del mouse: lo que hay en `(x, y)`.
    pub fn hit(&self, x: i32, y: i32) -> Option<FormationHit> {
        let point = Vec2::new(x as f32, y as f32);
        for (index, rect) in self.tokens.iter().enumerate() {
            if rect.contains(point) {
                return Some(FormationHit::Token(index));
            }
        }
        for (context, rect) in &self.tabs {
            if rect.contains(point) {
                return Some(FormationHit::Tab(*context));
            }
        }
        for (index, (_, rect)) in self.presets.iter().enumerate() {
            if rect.contains(point) {
                return Some(FormationHit::Preset(index));
            }
        }
        if self.save.contains(point) {
            return Some(FormationHit::Save);
        }
        if self.cancel.contains(point) {
            return Some(FormationHit::Cancel);
        }
        None
    }
}

/// Rectángulo en pantalla del token de un puesto dentro de la cancha.
fn token_rect(slot: &FormationSlot, pitch: &Rect) -> Rect {
    let center = Vec2::new(
        pitch.min.x + slot.y * pitch.width(),
        pitch.max.y - slot.x * pitch.height(),
    );
    let half = TOKEN_SIZE as f32 * 0.5;
    let inset = half + 2.0;
    let center = Vec2::new(
        center.x.clamp(pitch.min.x + inset, pitch.max.x - inset),
        center.y.clamp(pitch.min.y + inset, pitch.max.y - inset),
    );
    Rect::from_center_size(center, Vec2::splat(TOKEN_SIZE as f32))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rb_data::{FORMATION_SLOTS, PITCH_MARGIN};

    fn formation() -> Formation {
        Formation::preset("4-3-3").expect("4-3-3")
    }

    fn editor() -> FormationEditor {
        FormationEditor::new(formation())
    }

    fn editor_layout(editor: &FormationEditor) -> FormationEditorLayout {
        FormationEditorLayout::new(1280, 720, editor)
    }

    #[test]
    fn context_switch_cycles_and_edits_only_that_context() {
        let mut editor = editor();
        let base = editor.formation().slots.clone();

        assert_eq!(
            editor.input(FormationInput::NextContext),
            FormationOutcome::ContextChanged(FormationContext::WithBall)
        );
        assert_eq!(editor.context(), FormationContext::WithBall);
        assert_eq!(editor.slots(), base.as_slice());

        assert!(matches!(
            editor.input(FormationInput::Up),
            FormationOutcome::Moved {
                context: FormationContext::WithBall,
                slot: 0
            }
        ));
        assert!(editor
            .formation()
            .has_context_override(FormationContext::WithBall));
        assert_eq!(editor.formation().slots, base, "la base no cambia");

        editor.input(FormationInput::NextContext);
        assert_eq!(editor.context(), FormationContext::WithoutBall);
        editor.input(FormationInput::PrevContext);
        assert_eq!(editor.context(), FormationContext::WithBall);
        editor.input(FormationInput::PrevContext);
        assert_eq!(editor.context(), FormationContext::Kickoff);
    }

    #[test]
    fn keyboard_moves_the_selected_slot_and_clamps_at_the_pitch_edge() {
        let mut editor = editor();
        editor.select(0);
        let before = editor.selected_slot().unwrap().clone();
        assert!(matches!(
            editor.input(FormationInput::Right),
            FormationOutcome::Moved { slot: 0, .. }
        ));
        assert!(editor.selected_slot().unwrap().y > before.y);

        // Al borde derecho: sigue clampeando y avisa.
        for _ in 0..200 {
            editor.input(FormationInput::Right);
        }
        assert!((editor.selected_slot().unwrap().y - (1.0 - PITCH_MARGIN)).abs() < 1e-4);
        assert!(matches!(
            editor.input(FormationInput::Right),
            FormationOutcome::Blocked(_)
        ));

        // Arriba es hacia el arco rival.
        editor.select(5);
        let x = editor.selected_slot().unwrap().x;
        editor.input(FormationInput::Up);
        assert!(editor.selected_slot().unwrap().x > x);
        editor.input(FormationInput::Down);
        assert!((editor.selected_slot().unwrap().x - x).abs() < 1e-4);
    }

    #[test]
    fn slot_navigation_wraps() {
        let mut editor = editor();
        assert_eq!(
            editor.input(FormationInput::PrevSlot),
            FormationOutcome::Selected(FORMATION_SLOTS - 1)
        );
        assert_eq!(
            editor.input(FormationInput::NextSlot),
            FormationOutcome::Selected(0)
        );
        assert_eq!(editor.selected(), 0);
    }

    #[test]
    fn position_change_keeps_coordinates_and_only_edits_the_active_context() {
        let mut editor = editor();
        let base = editor.formation().slots.clone();
        let before = editor.selected_slot().unwrap().clone();
        assert_eq!(before.position, Position::Gk);

        editor.set_context(FormationContext::WithBall);
        assert_eq!(
            editor.input(FormationInput::NextPosition),
            FormationOutcome::Moved {
                context: FormationContext::WithBall,
                slot: 0
            }
        );
        assert_eq!(editor.selected_position(), Some(Position::Cb));
        let after = editor.selected_slot().unwrap().clone();
        assert_eq!(
            (after.x, after.y),
            (before.x, before.y),
            "cambiar el puesto no mueve el token"
        );
        assert!(editor
            .formation()
            .has_context_override(FormationContext::WithBall));
        assert_eq!(editor.formation().slots, base, "la base no cambia");
        // El contexto editado se quedó sin arquero: la validación lo marca.
        assert!(editor
            .issues()
            .iter()
            .any(|issue| issue.contains("falta el arquero")));
    }

    #[test]
    fn position_cycle_walks_every_position_and_wraps_both_ways() {
        let mut editor = editor();
        editor.select(5);
        let start = editor.selected_position().unwrap();
        let mut seen = vec![start];
        for _ in 0..Position::ALL.len() {
            editor.input(FormationInput::NextPosition);
            seen.push(editor.selected_position().unwrap());
        }
        assert_eq!(seen.last().copied(), Some(start), "el ciclo da la vuelta");
        for position in Position::ALL {
            assert!(seen.contains(&position), "falta {position:?} en {seen:?}");
        }
        for _ in 0..Position::ALL.len() {
            editor.input(FormationInput::PrevPosition);
        }
        assert_eq!(editor.selected_position(), Some(start));
    }

    #[test]
    fn assigning_a_goalkeeper_moves_the_role_instead_of_duplicating_it() {
        let mut editor = editor();
        editor.select(4);
        assert_eq!(editor.selected_position(), Some(Position::Rb));
        assert_eq!(
            editor.set_slot_position(Position::Gk),
            FormationOutcome::Moved {
                context: FormationContext::Kickoff,
                slot: 4
            }
        );
        let goalkeepers: Vec<usize> = editor
            .slots()
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.position.is_goalkeeper())
            .map(|(index, _)| index)
            .collect();
        assert_eq!(goalkeepers, vec![4]);
        assert_eq!(
            editor.position_at(FormationContext::Kickoff, 0),
            Some(Position::Rb),
            "el arquero anterior toma el puesto que dejó el slot"
        );
        assert!(editor.message().unwrap().contains("arquero anterior"));
        assert!(!editor
            .issues()
            .iter()
            .any(|issue| issue.contains("arqueros")));
    }

    #[test]
    fn more_than_eleven_slots_is_reported_and_blocks_saving() {
        let mut formation = formation();
        formation.slots.push(FormationSlot {
            position: Position::Cb,
            x: 0.5,
            y: 0.5,
        });
        let editor = FormationEditor::new(formation);
        assert_eq!(editor.slots().len(), FORMATION_SLOTS + 1);
        assert!(editor
            .issues()
            .iter()
            .any(|issue| issue.contains("11 puestos")));
        assert!(!editor.is_valid());
        assert!(!editor.can_save());
    }

    #[test]
    fn moving_and_changing_position_edit_the_same_slot() {
        let mut editor = editor();
        editor.select(4);
        let before = editor.selected_slot().unwrap().clone();
        assert!(matches!(
            editor.move_selected(0.2, 0.0),
            FormationOutcome::Moved { slot: 4, .. }
        ));
        let moved = editor.selected_slot().unwrap().clone();
        assert!(moved.x > before.x);
        assert_eq!(moved.position, before.position);
        assert!(editor.message().unwrap().contains("sugerencia por zona"));

        editor.input(FormationInput::NextPosition);
        let after = editor.selected_slot().unwrap();
        assert!(after.x > before.x, "cambiar el puesto no mueve el token");
        assert_ne!(after.position, before.position);
    }

    #[test]
    fn preset_resets_positions() {
        let mut editor = editor();
        editor.select(3);
        editor.set_slot_position(Position::Cf);
        assert_eq!(editor.selected_position(), Some(Position::Cf));
        assert!(editor.apply_preset("3-5-2"));
        let preset = Formation::preset("3-5-2").unwrap();
        for context in FormationContext::ALL {
            assert_eq!(
                editor.formation().context_slots(context),
                preset.slots.as_slice()
            );
        }
        assert_eq!(editor.selected_position(), Some(preset.slots[3].position));
    }

    #[test]
    fn position_suggestion_follows_the_pitch_zone() {
        assert_eq!(FormationEditor::suggest_position(0.04, 0.5), Position::Gk);
        assert_eq!(FormationEditor::suggest_position(0.22, 0.5), Position::Cb);
        assert_eq!(FormationEditor::suggest_position(0.22, 0.05), Position::Lb);
        assert_eq!(FormationEditor::suggest_position(0.22, 0.95), Position::Rb);
        assert_eq!(FormationEditor::suggest_position(0.40, 0.5), Position::Dmf);
        assert_eq!(FormationEditor::suggest_position(0.50, 0.5), Position::Cmf);
        assert_eq!(FormationEditor::suggest_position(0.58, 0.5), Position::Amf);
        assert_eq!(FormationEditor::suggest_position(0.72, 0.05), Position::Lwf);
        assert_eq!(FormationEditor::suggest_position(0.72, 0.95), Position::Rwf);
        assert_eq!(FormationEditor::suggest_position(0.92, 0.5), Position::Cf);
        // Coordenadas no finitas: se tratan como el centro de la cancha.
        assert_eq!(
            FormationEditor::suggest_position(f32::NAN, f32::INFINITY),
            Position::Cmf
        );
    }

    #[test]
    fn saved_positions_survive_reopening_the_editor() {
        let mut world = World::sample();
        let team = world.teams.values().next().unwrap().id;
        let mut editor = FormationEditor::for_team(&world, team);
        editor.select(2);
        let expected = Position::Cf;
        editor.set_slot_position(expected);
        assert!(editor.save(&mut world));
        let reopened = FormationEditor::for_team(&world, team);
        assert_eq!(
            reopened.position_at(FormationContext::Kickoff, 2),
            Some(expected)
        );
    }

    #[test]
    fn mouse_drag_moves_a_token_inside_the_pitch() {
        let mut editor = editor();
        let layout = editor_layout(&editor);
        let token = layout.token(3).unwrap();
        let center = token.center();

        assert_eq!(
            editor.begin_drag(&layout, center.x as i32, center.y as i32),
            Some(3)
        );
        assert!(editor.is_dragging());

        // Muy arriba a la izquierda: se acota al margen de la cancha.
        let outcome = editor.drag_to(&layout, -500, -500);
        assert!(matches!(outcome, FormationOutcome::Moved { slot: 3, .. }));
        let slot = editor.formation().slots[3].clone();
        assert!((slot.x - (1.0 - PITCH_MARGIN)).abs() < 1e-4);
        assert!((slot.y - PITCH_MARGIN).abs() < 1e-4);

        // El token se dibuja de nuevo dentro de la cancha.
        let layout = editor_layout(&editor);
        assert!(layout.pitch.contains(layout.token(3).unwrap().center()));

        assert!(editor.end_drag());
        assert!(!editor.end_drag());
    }

    #[test]
    fn click_selects_switches_contexts_and_applies_presets() {
        let mut editor = editor();
        let layout = editor_layout(&editor);

        assert_eq!(
            editor.click(FormationHit::Token(5)),
            FormationOutcome::Selected(5)
        );
        assert_eq!(editor.selected(), 5);

        let tab = layout.tab(FormationContext::WithoutBall).unwrap();
        assert_eq!(
            layout.hit(tab.min.x as i32 + 1, tab.min.y as i32 + 1),
            Some(FormationHit::Tab(FormationContext::WithoutBall))
        );
        assert_eq!(
            editor.click(FormationHit::Tab(FormationContext::WithoutBall)),
            FormationOutcome::ContextChanged(FormationContext::WithoutBall)
        );
        assert_eq!(editor.context(), FormationContext::WithoutBall);

        // Edita el contexto y después aplica un preset: se reinician los tres.
        editor.input(FormationInput::Up);
        assert!(editor
            .formation()
            .has_context_override(FormationContext::WithoutBall));
        let preset_index = Formation::preset_names()
            .iter()
            .position(|name| *name == "3-5-2")
            .unwrap();
        assert_eq!(
            editor.click(FormationHit::Preset(preset_index)),
            FormationOutcome::PresetApplied("3-5-2".into())
        );
        assert_eq!(editor.formation().name, "3-5-2");
        let preset = Formation::preset("3-5-2").unwrap();
        for context in FormationContext::ALL {
            assert_eq!(
                editor.formation().context_slots(context),
                preset.slots.as_slice()
            );
        }
    }

    #[test]
    fn preset_is_applied_to_the_three_contexts() {
        let mut editor = editor();
        for context in FormationContext::ALL {
            editor.set_context(context);
            editor.input(FormationInput::Up);
        }
        assert!(matches!(
            editor.input(FormationInput::NextPreset),
            FormationOutcome::PresetApplied(_)
        ));
        let name = editor.formation().name.clone();
        let preset = Formation::preset(&name).unwrap();
        for context in FormationContext::ALL {
            assert_eq!(
                editor.formation().context_slots(context),
                preset.slots.as_slice()
            );
            assert_eq!(editor.formation().context_len(context), FORMATION_SLOTS);
        }
    }

    #[test]
    fn overlap_is_reported_and_blocks_saving() {
        let mut editor = editor();
        let (x, y) = {
            let slot = &editor.formation().slots[0];
            (slot.x, slot.y)
        };
        editor.select(1);
        editor.place_selected(x, y);
        let issues = editor.issues();
        assert!(
            issues.iter().any(|issue| issue.contains("se superponen")),
            "{issues:?}"
        );
        assert!(!editor.is_valid());
        assert!(!editor.can_save());

        let mut world = World::sample();
        let team = world.teams.values().next().unwrap().id;
        let before = world.team(team).unwrap().tactics.formation.clone();
        assert!(!editor.save_to(&mut world, team));
        assert_eq!(world.team(team).unwrap().tactics.formation, before);
    }

    #[test]
    fn save_writes_the_draft_and_cancel_discards_it() {
        let mut world = World::sample();
        let team = world.teams.values().next().unwrap().id;
        let mut editor = FormationEditor::for_team(&world, team);
        assert_eq!(editor.team(), Some(team));

        editor.set_context(FormationContext::WithBall);
        editor.input(FormationInput::Right);
        assert!(editor.is_dirty());

        assert!(editor.save(&mut world));
        assert!(!editor.is_dirty());
        assert!(world
            .team(team)
            .unwrap()
            .tactics
            .formation
            .has_context_override(FormationContext::WithBall));

        // Cancelar descarta el nuevo borrador.
        let saved = world.team(team).unwrap().tactics.formation.clone();
        let mut editor = FormationEditor::for_team(&world, team);
        editor.input(FormationInput::Left);
        editor.select(2);
        editor.cancel();
        assert_eq!(editor.formation(), &saved);
        assert!(!editor.is_dirty());
        assert_eq!(
            world.team(team).unwrap().tactics.formation,
            saved,
            "cancelar no toca el mundo"
        );
    }

    #[test]
    fn layout_keeps_tokens_tabs_presets_and_buttons_on_screen() {
        let editor = editor();
        let layout = editor_layout(&editor);
        assert_eq!(layout.tokens.len(), FORMATION_SLOTS);
        assert_eq!(layout.tabs.len(), FormationContext::ALL.len());
        assert_eq!(layout.presets.len(), Formation::preset_names().len());

        let inside = |rect: &Rect| {
            rect.min.x >= 0.0
                && rect.min.y >= 0.0
                && rect.max.x <= layout.screen.max.x
                && rect.max.y <= layout.screen.max.y
        };
        for token in &layout.tokens {
            assert!(inside(token));
            assert!(layout.pitch.contains(token.center()));
        }
        for (_, tab) in &layout.tabs {
            assert!(inside(tab));
        }
        for (_, preset) in &layout.presets {
            assert!(inside(preset));
        }
        assert!(inside(&layout.save));
        assert!(inside(&layout.cancel));
        assert_eq!(
            layout.hit(layout.save.center().x as i32, layout.save.center().y as i32),
            Some(FormationHit::Save)
        );
        assert_eq!(
            layout.hit(
                layout.cancel.center().x as i32,
                layout.cancel.center().y as i32
            ),
            Some(FormationHit::Cancel)
        );
        assert_eq!(layout.hit(-10, -10), None);
    }

    #[test]
    fn layout_works_at_the_minimum_size() {
        let editor = editor();
        let layout = FormationEditorLayout::new(1, 1, &editor);
        assert_eq!(layout.screen.max.x, MIN_WIDTH as f32);
        assert_eq!(layout.screen.max.y, MIN_HEIGHT as f32);
        assert_eq!(layout.tokens.len(), FORMATION_SLOTS);
        assert!(layout.pitch.width() > 0.0 && layout.pitch.height() > 0.0);
    }

    #[test]
    fn pitch_fraction_inverts_the_token_projection() {
        let editor = editor();
        let layout = editor_layout(&editor);
        let slot = editor.formation().slots[4].clone();
        let center = layout.slot_center(&slot);
        let (x, y) = layout.pitch_fraction(center.x as i32, center.y as i32);
        assert!((x - slot.x).abs() < 0.01, "{x} vs {}", slot.x);
        assert!((y - slot.y).abs() < 0.01, "{y} vs {}", slot.y);
    }

    #[test]
    fn summary_and_help_cover_the_editor_state() {
        let editor = editor();
        let summary = editor.summary();
        assert!(summary.contains("4-3-3"));
        assert!(summary.contains("Inicio"));
        assert!(summary.contains("GK"), "{summary}");
        assert!(summary.contains("válida"));
        assert_eq!(editor.help_lines().len(), 6);
        assert!(editor
            .help_lines()
            .iter()
            .any(|line| line.contains("R / T")));
        assert_eq!(editor.message(), None);
        assert_eq!(editor.context_label(FormationContext::Kickoff), "Inicio");
    }

    #[test]
    fn editor_without_team_cannot_save() {
        let mut editor = editor();
        let mut world = World::sample();
        assert!(!editor.save(&mut world));
        assert_eq!(editor.message(), Some("el editor no tiene equipo asociado"));
    }
}
