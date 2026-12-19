//! Estado sin ventana del editor de formación de la app.
//!
//! Envuelve a [`rb_ui::FormationEditor`] (tres contextos estilo PES, presets,
//! validación y guardado) con el layout de pantalla ya calculado y el mouse
//! resuelto contra ese layout. El bucle de ventana de `window_ui` sólo traduce
//! eventos a llamadas de esta pantalla y dibuja lo que ella expone, así que toda
//! la interacción se puede probar sin abrir una ventana.

// `Vec2` y `Formation` sólo aparecen en los accesores que usan los tests.
#[cfg(test)]
use rb_core::math::Vec2;
#[cfg(test)]
use rb_data::Formation;
use rb_data::{FormationContext, TeamId, World};
use rb_ui::{
    FormationEditor, FormationEditorLayout, FormationHit, FormationInput, FormationOutcome,
};

/// Distancia en píxeles a partir de la cual un clic sobre un token pasa a ser
/// un arrastre.
pub const DRAG_THRESHOLD: i32 = 5;

/// Qué dejó soltar el botón izquierdo sobre la cancha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PitchRelease {
    /// No había nada apretado.
    None,
    /// Fue un clic sobre el token `index` (sin arrastrar).
    Click(usize),
    /// Terminó el arrastre del token `index`: su posición ya se actualizó.
    Dropped(usize),
}

/// Máquina de estados del clic y arrastre de un token de la cancha.
///
/// Un clic y un arrastre empiezan igual (botón apretado sobre el token). El
/// arrastre arranca recién cuando el mouse se movió más de [`DRAG_THRESHOLD`]
/// píxeles: así un clic sigue eligiendo/intercambiando jugador y un arrastre
/// mueve el puesto, sin que uno se coma al otro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PitchDrag {
    /// Token apretado que todavía no se movió: al soltar es un clic.
    pending: Option<(usize, i32, i32)>,
    /// Token que se está arrastrando.
    dragging: Option<usize>,
}

impl PitchDrag {
    /// Botón izquierdo apretado sobre el token `index`.
    pub fn press(&mut self, index: usize, x: i32, y: i32) {
        self.pending = Some((index, x, y));
        self.dragging = None;
    }

    /// Movimiento del mouse. Devuelve el token que se arrastra, si hay uno.
    pub fn moved(&mut self, x: i32, y: i32) -> Option<usize> {
        if let Some(index) = self.dragging {
            return Some(index);
        }
        let (index, start_x, start_y) = self.pending?;
        if (x - start_x).abs() >= DRAG_THRESHOLD || (y - start_y).abs() >= DRAG_THRESHOLD {
            self.pending = None;
            self.dragging = Some(index);
        }
        self.dragging
    }

    /// Token que se está arrastrando.
    #[cfg(test)]
    pub fn dragging(&self) -> Option<usize> {
        self.dragging
    }

    /// Botón izquierdo soltado: resuelve si fue clic o fin de arrastre.
    pub fn release(&mut self) -> PitchRelease {
        if let Some(index) = self.dragging.take() {
            self.pending = None;
            return PitchRelease::Dropped(index);
        }
        match self.pending.take() {
            Some((index, _, _)) => PitchRelease::Click(index),
            None => PitchRelease::None,
        }
    }

    /// Cancela lo apretado o arrastrado (cambio de pantalla, foco, etc.).
    #[cfg(test)]
    pub fn cancel(&mut self) {
        self.pending = None;
        self.dragging = None;
    }
}

/// Editor de formación con su layout y el estado del mouse.
///
/// El layout se recalcula después de cada cambio: cambiar de contexto cambia
/// los puestos y mover un token cambia su rectángulo, y el hit-test del mouse
/// tiene que ver siempre el mismo dibujo que el jugador.
#[derive(Debug, Clone, PartialEq)]
pub struct FormationScreen {
    editor: FormationEditor,
    width: i32,
    height: i32,
    layout: FormationEditorLayout,
    hover: Option<FormationHit>,
}

impl FormationScreen {
    /// Pantalla sobre un editor ya armado, para un tamaño lógico dado.
    pub fn new(editor: FormationEditor, width: i32, height: i32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let layout = FormationEditorLayout::new(width, height, &editor);
        Self {
            editor,
            width,
            height,
            layout,
            hover: None,
        }
    }

    /// Pantalla para editar la formación de un equipo del mundo.
    pub fn for_team(world: &World, team: TeamId, width: i32, height: i32) -> Self {
        Self::new(FormationEditor::for_team(world, team), width, height)
    }

    /// Editor subyacente (borrador, contexto y puesto elegido).
    pub fn editor(&self) -> &FormationEditor {
        &self.editor
    }

    /// Layout de pantalla vigente.
    pub fn layout(&self) -> &FormationEditorLayout {
        &self.layout
    }

    /// Zona interactiva bajo el mouse, si hay alguna.
    pub fn hover(&self) -> Option<FormationHit> {
        self.hover
    }

    /// Ancho lógico actual (lo usan los tests del layout).
    #[cfg(test)]
    pub fn width(&self) -> i32 {
        self.width
    }

    /// Alto lógico actual (lo usan los tests del layout).
    #[cfg(test)]
    pub fn height(&self) -> i32 {
        self.height
    }

    /// Recalcula el layout tras un cambio del editor.
    fn refresh(&mut self) {
        self.layout = FormationEditorLayout::new(self.width, self.height, &self.editor);
    }

    /// Cambia el tamaño lógico de la pantalla.
    pub fn resize(&mut self, width: i32, height: i32) {
        self.width = width.max(1);
        self.height = height.max(1);
        self.refresh();
    }

    /// Actualiza el hover con la posición del mouse (lo usan los tests).
    #[cfg(test)]
    pub fn hover_at(&mut self, x: i32, y: i32) -> Option<FormationHit> {
        self.hover = self.layout.hit(x, y);
        self.hover
    }

    /// Procesa una acción de teclado/gamepad.
    pub fn input(&mut self, input: FormationInput) -> FormationOutcome {
        let outcome = self.editor.input(input);
        self.refresh();
        outcome
    }

    /// Clic o arrastre con el botón izquierdo en `(x, y)`.
    ///
    /// Sobre un token empieza el arrastre; sobre una pestaña, preset o botón es
    /// un clic normal. Devuelve lo que resolvió el editor.
    pub fn mouse_down(&mut self, x: i32, y: i32) -> FormationOutcome {
        self.hover = self.layout.hit(x, y);
        let outcome = match self.hover {
            Some(FormationHit::Token(_)) => {
                self.editor.begin_drag(&self.layout, x, y);
                FormationOutcome::Selected(self.editor.selected())
            }
            Some(hit) => self.editor.click(hit),
            None => FormationOutcome::None,
        };
        self.refresh();
        outcome
    }

    /// Movimiento del mouse: actualiza el hover y, si hay un arrastre en curso,
    /// lleva el token a la posición de la cancha.
    pub fn mouse_move(&mut self, x: i32, y: i32) -> FormationOutcome {
        self.hover = self.layout.hit(x, y);
        if !self.editor.is_dragging() {
            return FormationOutcome::None;
        }
        let outcome = self.editor.drag_to(&self.layout, x, y);
        self.refresh();
        outcome
    }

    /// Suelta el botón: termina el arrastre. Devuelve `true` si había uno.
    pub fn mouse_up(&mut self) -> bool {
        let ended = self.editor.end_drag();
        self.refresh();
        ended
    }

    /// Coloca el puesto elegido en coordenadas normalizadas de la cancha (lo
    /// usan los tests; la ventana entra por [`FormationScreen::mouse_down`]).
    #[cfg(test)]
    pub fn place_selected(&mut self, x: f32, y: f32) -> FormationOutcome {
        let outcome = self.editor.place_selected(x, y);
        self.refresh();
        outcome
    }

    /// Aplica el preset `index` a los tres contextos.
    pub fn preset(&mut self, index: usize) -> FormationOutcome {
        let outcome = self.editor.click(FormationHit::Preset(index));
        self.refresh();
        outcome
    }

    /// Elige la pestaña de un contexto.
    pub fn set_context(&mut self, context: FormationContext) -> FormationOutcome {
        let outcome = self.editor.click(FormationHit::Tab(context));
        self.refresh();
        outcome
    }

    /// Guarda el borrador (los tres contextos) en el equipo del mundo.
    #[cfg(test)]
    pub fn save(&mut self, world: &mut World) -> bool {
        let saved = self.editor.save(world);
        self.refresh();
        saved
    }

    /// Descarta el borrador y vuelve a la formación original (lo usan los tests).
    #[cfg(test)]
    pub fn cancel(&mut self) -> Formation {
        let formation = self.editor.cancel();
        self.refresh();
        formation
    }

    /// Problemas del contexto activo.
    pub fn issues(&self) -> Vec<String> {
        self.editor.issues()
    }

    /// Problemas de todos los contextos guardados.
    pub fn all_issues(&self) -> Vec<(FormationContext, String)> {
        self.editor.all_issues()
    }

    /// Centro en pantalla del token de un puesto del contexto activo.
    #[cfg(test)]
    pub fn token_center(&self, slot: usize) -> Option<Vec2> {
        self.layout.token(slot).map(|rect| rect.center())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        World::sample()
    }

    #[test]
    fn a_press_and_a_small_move_stays_a_click() {
        let mut drag = PitchDrag::default();
        assert_eq!(drag.moved(10, 10), None);
        drag.press(4, 10, 10);
        assert_eq!(drag.moved(12, 12), None, "dentro del umbral todavía no arrastra");
        assert_eq!(drag.dragging(), None);
        assert_eq!(drag.release(), PitchRelease::Click(4));
        assert_eq!(drag.release(), PitchRelease::None);
    }

    #[test]
    fn moving_past_the_threshold_starts_the_drag_and_release_drops_it() {
        let mut drag = PitchDrag::default();
        drag.press(7, 100, 100);
        assert_eq!(drag.moved(100 + DRAG_THRESHOLD, 100), Some(7));
        assert_eq!(drag.dragging(), Some(7));
        // Los movimientos siguientes siguen el arrastre sin volver a empezar.
        assert_eq!(drag.moved(140, 130), Some(7));
        assert_eq!(drag.release(), PitchRelease::Dropped(7));
        assert_eq!(drag.dragging(), None);
    }

    #[test]
    fn cancel_discards_both_states() {
        let mut drag = PitchDrag::default();
        drag.press(1, 0, 0);
        drag.cancel();
        assert_eq!(drag.release(), PitchRelease::None);
        drag.press(2, 0, 0);
        drag.moved(20, 0);
        drag.cancel();
        assert_eq!(drag.dragging(), None);
        assert_eq!(drag.release(), PitchRelease::None);
    }

    fn team(world: &World) -> TeamId {
        *world.teams.keys().next().expect("el mundo tiene equipos")
    }

    fn screen(world: &World) -> FormationScreen {
        FormationScreen::for_team(world, team(world), 1280, 720)
    }

    #[test]
    fn starts_on_the_kickoff_context_with_a_full_layout() {
        let world = world();
        let screen = screen(&world);
        assert_eq!(screen.editor().context(), FormationContext::Kickoff);
        assert_eq!(screen.layout().tokens.len(), screen.editor().slots().len());
        assert!(screen.layout().tokens.len() >= 11);
        assert_eq!(screen.layout().tabs.len(), FormationContext::ALL.len());
        assert_eq!(
            screen.layout().presets.len(),
            Formation::preset_names().len()
        );
        assert_eq!(screen.width(), 1280);
        assert_eq!(screen.height(), 720);
    }

    #[test]
    fn clicking_a_tab_switches_context_and_rebuilds_the_tokens() {
        let world = world();
        let mut screen = screen(&world);
        let tab = screen
            .layout()
            .tab(FormationContext::WithBall)
            .expect("pestaña con pelota");
        let center = tab.center();
        assert_eq!(
            screen.hover_at(center.x as i32, center.y as i32),
            Some(FormationHit::Tab(FormationContext::WithBall))
        );
        assert_eq!(
            screen.mouse_down(center.x as i32, center.y as i32),
            FormationOutcome::ContextChanged(FormationContext::WithBall)
        );
        assert_eq!(screen.editor().context(), FormationContext::WithBall);
        assert_eq!(screen.layout().tokens.len(), 11);
    }

    #[test]
    fn editing_a_context_is_saved_to_the_team_and_the_base_stays() {
        let mut world = world();
        let team = team(&world);
        let base = world.team(team).unwrap().tactics.formation.slots.clone();
        let mut screen = screen(&world);
        screen.set_context(FormationContext::WithBall);

        let before = screen.editor().slots()[0].clone();
        assert!(matches!(
            screen.input(FormationInput::Right),
            FormationOutcome::Moved {
                context: FormationContext::WithBall,
                slot: 0
            }
        ));
        let edited = screen.editor().slots()[0].clone();
        assert!(edited.y > before.y, "el token se movió a la derecha");
        assert!(screen.editor().formation().has_context_override(FormationContext::WithBall));

        assert!(screen.save(&mut world));
        let formation = &world.team(team).unwrap().tactics.formation;
        assert_eq!(formation.slots, base, "el contexto de inicio no se toca");
        assert_eq!(
            formation.context_slots(FormationContext::WithBall)[0].y,
            edited.y
        );
        assert!(formation.has_context_override(FormationContext::WithBall));
    }

    #[test]
    fn each_context_is_edited_independently() {
        let world = world();
        let mut screen = screen(&world);
        screen.set_context(FormationContext::WithBall);
        screen.input(FormationInput::Right);
        let with_ball = screen.editor().slots()[0].clone();

        screen.set_context(FormationContext::WithoutBall);
        screen.input(FormationInput::Left);
        let without_ball = screen.editor().slots()[0].clone();

        assert!(with_ball.y > without_ball.y);
        assert!(screen
            .editor()
            .formation()
            .has_context_override(FormationContext::WithBall));
        assert!(screen
            .editor()
            .formation()
            .has_context_override(FormationContext::WithoutBall));
    }

    #[test]
    fn the_three_contexts_keep_distinct_positions() {
        let world = world();
        let mut screen = screen(&world);
        // Cada contexto mueve el mismo puesto una cantidad distinta.
        let mut expected = Vec::new();
        for (index, context) in FormationContext::ALL.iter().enumerate() {
            screen.set_context(*context);
            for _ in 0..=index {
                screen.input(FormationInput::Up);
            }
            expected.push(screen.editor().slots()[0].clone());
        }
        // Recorrer los contextos en cualquier orden devuelve cada posición.
        for (context, slot) in FormationContext::ALL.iter().rev().zip(expected.iter().rev()) {
            screen.set_context(*context);
            assert_eq!(screen.editor().slots()[0], *slot, "contexto {context:?}");
        }
        assert_ne!(expected[0].x, expected[1].x);
        assert_ne!(expected[1].x, expected[2].x);
    }

    #[test]
    fn dragging_a_token_onto_another_reports_the_overlap() {
        let world = world();
        let mut screen = screen(&world);
        let first = screen.layout().token(0).expect("token 0").center();
        let second = screen.layout().token(1).expect("token 1").center();
        // Arrastra el token 1 encima del 0.
        screen.mouse_down(second.x as i32, second.y as i32);
        screen.mouse_move(first.x as i32, first.y as i32);
        let issues = screen.issues();
        assert!(
            issues.iter().any(|issue| issue.contains("se superponen")),
            "{issues:?}"
        );
        assert!(!screen.editor().is_valid());
        screen.mouse_up();
    }

    #[test]
    fn mouse_drag_moves_the_token_and_rebuilds_the_layout() {
        let world = world();
        let mut screen = screen(&world);
        let token = screen.layout().token(3).expect("token del puesto 3");
        let center = token.center();
        assert_eq!(
            screen.mouse_down(center.x as i32, center.y as i32),
            FormationOutcome::Selected(3)
        );
        assert!(screen.editor().is_dragging());

        let pitch = screen.layout().pitch;
        // Arriba al centro de la cancha: x normalizada cerca de 1 (arco rival)
        // e y en el medio.
        let target_x = (pitch.min.x + pitch.width() / 2.0) as i32;
        let target_y = (pitch.min.y + 8.0) as i32;
        assert!(matches!(
            screen.mouse_move(target_x, target_y),
            FormationOutcome::Moved { slot: 3, .. }
        ));
        let slot = &screen.editor().slots()[3];
        assert!((slot.x - 0.98).abs() < 0.03, "x {}", slot.x);
        assert!((slot.y - 0.5).abs() < 0.03, "y {}", slot.y);

        assert!(screen.mouse_up());
        assert!(!screen.mouse_up());
        assert!(!screen.editor().is_dragging());
        // El token se redibuja en su nueva posición.
        let moved = screen.layout().token(3).unwrap();
        assert!(screen.layout().pitch.contains(moved.center()));
    }

    #[test]
    fn preset_click_resets_the_three_contexts() {
        let world = world();
        let mut screen = screen(&world);
        screen.set_context(FormationContext::WithBall);
        screen.input(FormationInput::Right);
        assert!(screen.editor().formation().has_context_override(FormationContext::WithBall));

        let index = Formation::preset_names()
            .iter()
            .position(|name| *name == "3-5-2")
            .expect("3-5-2 existe");
        assert_eq!(
            screen.preset(index),
            FormationOutcome::PresetApplied("3-5-2".into())
        );
        assert_eq!(screen.editor().formation().name, "3-5-2");
        for context in FormationContext::ALL {
            assert!(!screen.editor().formation().has_context_override(context));
        }
    }

    #[test]
    fn invalid_context_blocks_saving_and_reports_issues() {
        let mut world = world();
        let team = team(&world);
        let before = world.team(team).unwrap().tactics.formation.clone();
        let mut screen = screen(&world);

        // Mueve el puesto 1 encima del 0: se superponen y el contexto es inválido.
        let first = screen.editor().slots()[0].clone();
        screen.input(FormationInput::NextSlot);
        assert!(matches!(
            screen.place_selected(first.x, first.y),
            FormationOutcome::Moved { slot: 1, .. }
        ));
        assert!(screen
            .issues()
            .iter()
            .any(|issue| issue.contains("se superponen")));
        assert!(!screen.save(&mut world));
        assert_eq!(world.team(team).unwrap().tactics.formation, before);
        assert!(screen.editor().message().is_some());
    }

    #[test]
    fn cancel_discards_the_draft() {
        let world = world();
        let mut screen = screen(&world);
        let original = screen.editor().formation().clone();
        screen.set_context(FormationContext::WithoutBall);
        screen.input(FormationInput::Up);
        assert!(screen.editor().is_dirty());
        screen.cancel();
        assert!(!screen.editor().is_dirty());
        assert_eq!(screen.editor().formation(), &original);
        assert!(!screen
            .editor()
            .formation()
            .has_context_override(FormationContext::WithoutBall));
    }

    #[test]
    fn hovering_empty_space_clears_the_hit() {
        let world = world();
        let mut screen = screen(&world);
        assert_eq!(screen.hover_at(-50, -50), None);
        assert_eq!(screen.hover(), None);
        let token = screen.layout().token(0).unwrap();
        let center = token.center();
        assert_eq!(
            screen.hover_at(center.x as i32, center.y as i32),
            Some(FormationHit::Token(0))
        );
        assert_eq!(screen.token_center(0), Some(center));
    }
}
