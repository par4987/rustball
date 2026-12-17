//! Flujo público del editor de formaciones con tres contextos, sin ventana.
//!
//! Usa sólo lo que re-exporta `rb-ui`: estado del editor, layout, hit-test,
//! entradas abstractas y guardado sobre el mundo de `rb-data`.

use rb_data::jsonable::Jsonable;
use rb_data::{Formation, FormationContext, Position, TeamId, World};
use rb_ui::{
    FormationEditor, FormationEditorLayout, FormationHit, FormationInput, FormationOutcome,
};

fn world_and_team() -> (World, TeamId) {
    let world = World::sample();
    let team = world
        .teams
        .values()
        .max_by_key(|team| team.squad.len())
        .expect("hay equipos")
        .id;
    (world, team)
}

#[test]
fn edit_three_contexts_and_save_through_public_api() {
    let (mut world, team) = world_and_team();
    let mut editor = FormationEditor::for_team(&world, team);
    assert_eq!(editor.team(), Some(team));

    // Mueve un puesto en la alineación de inicio.
    editor.input(FormationInput::NextSlot);
    let selected = editor.selected();
    assert!(matches!(
        editor.input(FormationInput::Up),
        FormationOutcome::Moved {
            context: FormationContext::Kickoff,
            slot
        } if slot == selected
    ));

    // Cambia a "con pelota" y mueve otro puesto.
    assert_eq!(
        editor.input(FormationInput::NextContext),
        FormationOutcome::ContextChanged(FormationContext::WithBall)
    );
    editor.input(FormationInput::Right);
    assert!(editor
        .formation()
        .has_context_override(FormationContext::WithBall));

    // "Sin pelota" sigue usando la base hasta que se edite.
    assert!(!editor
        .formation()
        .has_context_override(FormationContext::WithoutBall));

    assert!(editor.is_valid(), "{:?}", editor.all_issues());
    assert!(editor.save(&mut world));

    let saved = world.team(team).unwrap().tactics.formation.clone();
    assert!(saved.has_context_override(FormationContext::WithBall));
    assert_eq!(saved.context_len(FormationContext::WithBall), 11);

    // El JSON conserva los tres contextos y el formato viejo sigue leyéndose.
    let json = saved.to_json();
    assert!(json.get("contexts").is_some());
    let back = Formation::from_json(&json).unwrap();
    assert_eq!(saved, back);
}

#[test]
fn layout_hit_test_drives_mouse_drag_and_context_tabs() {
    let (world, team) = world_and_team();
    let mut editor = FormationEditor::for_team(&world, team);
    let layout = FormationEditorLayout::new(1280, 720, &editor);
    assert_eq!(layout.tokens.len(), 11);

    // Agarra el token 1 y lo arrastra a una esquina: se acota a la cancha.
    let token = layout.token(1).unwrap();
    let center = token.center();
    assert_eq!(
        editor.begin_drag(&layout, center.x as i32, center.y as i32),
        Some(1)
    );
    assert!(matches!(
        editor.drag_to(&layout, 5, 5),
        FormationOutcome::Moved { slot: 1, .. }
    ));
    assert!(editor.end_drag());

    // Clic en la pestaña "sin pelota": cambia el contexto activo.
    let tab = layout.tab(FormationContext::WithoutBall).unwrap();
    assert_eq!(
        layout.hit(tab.center().x as i32, tab.center().y as i32),
        Some(FormationHit::Tab(FormationContext::WithoutBall))
    );
    assert_eq!(
        editor.begin_drag(&layout, tab.center().x as i32, tab.center().y as i32),
        None
    );
    assert_eq!(editor.context(), FormationContext::WithoutBall);
}

#[test]
fn preset_resets_contexts_and_cancel_restores_the_original() {
    let (world, team) = world_and_team();
    let original = world.team(team).unwrap().tactics.formation.clone();
    let mut editor = FormationEditor::for_team(&world, team);

    // Edita los tres contextos.
    for context in FormationContext::ALL {
        editor.set_context(context);
        editor.input(FormationInput::Up);
    }
    assert!(editor
        .formation()
        .has_context_override(FormationContext::WithBall));
    assert!(editor
        .formation()
        .has_context_override(FormationContext::WithoutBall));

    // Aplicar un preset reinicia los tres contextos a la alineación del preset.
    let preset_name = Formation::preset_names()[2];
    assert!(editor.apply_preset(preset_name));
    let preset = Formation::preset(preset_name).unwrap();
    for context in FormationContext::ALL {
        assert_eq!(
            editor.formation().context_slots(context),
            preset.slots.as_slice()
        );
    }

    // Cancelar descarta el borrador y deja el mundo intacto.
    editor.cancel();
    assert_eq!(editor.formation(), &original);
    assert!(!editor.is_dirty());
    assert_eq!(world.team(team).unwrap().tactics.formation, original);
}

#[test]
fn invalid_overlap_blocks_save_until_fixed() {
    let (mut world, team) = world_and_team();
    let mut editor = FormationEditor::for_team(&world, team);
    let (x, y) = {
        let slot = &editor.formation().slots[0];
        (slot.x, slot.y)
    };
    editor.select(1);
    editor.place_selected(x, y);
    assert!(!editor.is_valid());
    assert!(editor
        .issues()
        .iter()
        .any(|issue| issue.contains("se superponen")));
    assert!(!editor.save(&mut world));
}

#[test]
fn change_position_through_public_api_and_roundtrip() {
    let (mut world, team) = world_and_team();
    let mut editor = FormationEditor::for_team(&world, team);
    editor.select(10);
    let before = editor.position_at(FormationContext::Kickoff, 10).unwrap();

    assert!(matches!(
        editor.input(FormationInput::NextPosition),
        FormationOutcome::Moved {
            context: FormationContext::Kickoff,
            slot: 10
        }
    ));
    let changed = editor.position_at(FormationContext::Kickoff, 10).unwrap();
    assert_ne!(changed, before);
    assert_eq!(editor.selected_position(), Some(changed));
    assert!(editor.is_valid(), "{:?}", editor.all_issues());
    assert!(editor.save(&mut world));

    let saved = world.team(team).unwrap().tactics.formation.clone();
    assert_eq!(saved.slots[10].position, changed);
    let back = Formation::from_json(&saved.to_json()).unwrap();
    assert_eq!(saved, back);
}

#[test]
fn goalkeeper_stays_unique_when_changing_positions() {
    let (world, team) = world_and_team();
    let mut editor = FormationEditor::for_team(&world, team);
    let keeper = editor
        .slots()
        .iter()
        .position(|slot| slot.position.is_goalkeeper())
        .expect("la formación tiene arquero");
    let other = (0..editor.slots().len())
        .find(|index| *index != keeper)
        .expect("hay más de un puesto");
    let other_before = editor
        .position_at(FormationContext::Kickoff, other)
        .unwrap();

    editor.select(other);
    editor.set_slot_position(Position::Gk);
    let goalkeepers = editor
        .slots()
        .iter()
        .filter(|slot| slot.position.is_goalkeeper())
        .count();
    assert_eq!(goalkeepers, 1);
    assert_eq!(
        editor.position_at(FormationContext::Kickoff, keeper),
        Some(other_before),
        "el arquero anterior toma el puesto que dejó el slot"
    );
}
