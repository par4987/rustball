//! Contextos de formación (inicio, con pelota, sin pelota) y utilidades de
//! edición y validación.
//!
//! [`Formation`] guarda la alineación base en `slots` (el contexto de inicio) y
//! las variantes de "con pelota" y "sin pelota" en [`FormationContexts`]. Una
//! variante vacía significa "usar la base": así los datos viejos siguen siendo
//! válidos y el JSON sólo crece cuando el usuario edita otro contexto.
//!
//! Coordenadas normalizadas de cada puesto: `x` = 0 arco propio .. 1 arco rival,
//! `y` = 0 banda izquierda .. 1 banda derecha.

use crate::jsonable::{Json, Jsonable};
use crate::model::{Formation, FormationSlot};

/// Puestos que tiene una formación completa.
pub const FORMATION_SLOTS: usize = 11;

/// Margen mínimo entre un puesto y el borde de la cancha.
pub const PITCH_MARGIN: f32 = 0.02;

/// Distancia mínima entre dos puestos del mismo contexto antes de considerarlos
/// superpuestos (en coordenadas normalizadas).
pub const MIN_SLOT_DISTANCE: f32 = 0.06;

/// Alineación de un equipo según el momento del partido, como en PES.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FormationContext {
    /// Inicio / saque: es la alineación base (`Formation::slots`).
    #[default]
    Kickoff,
    /// Con pelota: se edita en `contexts.with_ball`.
    WithBall,
    /// Sin pelota: se edita en `contexts.without_ball`.
    WithoutBall,
}

impl FormationContext {
    pub const ALL: [FormationContext; 3] = [
        FormationContext::Kickoff,
        FormationContext::WithBall,
        FormationContext::WithoutBall,
    ];

    pub fn index(self) -> usize {
        match self {
            FormationContext::Kickoff => 0,
            FormationContext::WithBall => 1,
            FormationContext::WithoutBall => 2,
        }
    }

    pub fn from_index(index: usize) -> FormationContext {
        Self::ALL[index % Self::ALL.len()]
    }

    /// Etiqueta para la UI: `Inicio`, `Con pelota`, `Sin pelota`.
    pub fn label(self) -> &'static str {
        match self {
            FormationContext::Kickoff => "Inicio",
            FormationContext::WithBall => "Con pelota",
            FormationContext::WithoutBall => "Sin pelota",
        }
    }

    /// Etiqueta corta para pestañas: `INI`, `CP`, `SP`.
    pub fn short_label(self) -> &'static str {
        match self {
            FormationContext::Kickoff => "INI",
            FormationContext::WithBall => "CP",
            FormationContext::WithoutBall => "SP",
        }
    }

    pub fn next(self) -> FormationContext {
        Self::from_index(self.index() + 1)
    }

    pub fn prev(self) -> FormationContext {
        Self::from_index(self.index() + Self::ALL.len() - 1)
    }
}

crate::impl_json_enum!(FormationContext {
    Kickoff,
    WithBall,
    WithoutBall
});

/// Variantes de la formación que no son la base.
///
/// `kickoff` no se guarda acá: es [`Formation::slots`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FormationContexts {
    /// Puestos de "con pelota". Vacío = usar la base.
    pub with_ball: Vec<FormationSlot>,
    /// Puestos de "sin pelota". Vacío = usar la base.
    pub without_ball: Vec<FormationSlot>,
}

impl FormationContexts {
    /// `true` si ningún contexto tiene variante propia.
    pub fn is_empty(&self) -> bool {
        self.with_ball.is_empty() && self.without_ball.is_empty()
    }

    /// Variante guardada de `context` (`None` para inicio o si no hay override).
    pub fn get(&self, context: FormationContext) -> Option<&[FormationSlot]> {
        match context {
            FormationContext::Kickoff => None,
            FormationContext::WithBall => {
                (!self.with_ball.is_empty()).then_some(self.with_ball.as_slice())
            }
            FormationContext::WithoutBall => {
                (!self.without_ball.is_empty()).then_some(self.without_ball.as_slice())
            }
        }
    }

    fn get_mut(&mut self, context: FormationContext) -> Option<&mut Vec<FormationSlot>> {
        match context {
            FormationContext::Kickoff => None,
            FormationContext::WithBall => Some(&mut self.with_ball),
            FormationContext::WithoutBall => Some(&mut self.without_ball),
        }
    }

    /// Reemplaza la variante de `context`. Devuelve `false` para inicio.
    pub fn set(&mut self, context: FormationContext, slots: Vec<FormationSlot>) -> bool {
        match self.get_mut(context) {
            Some(target) => {
                *target = slots;
                true
            }
            None => false,
        }
    }

    /// Borra la variante de `context` para que vuelva a usar la base.
    pub fn clear(&mut self, context: FormationContext) -> bool {
        self.set(context, Vec::new())
    }

    fn prune(&mut self, base: &[FormationSlot]) -> bool {
        let mut changed = false;
        for context in [FormationContext::WithBall, FormationContext::WithoutBall] {
            if let Some(slots) = self.get_mut(context) {
                if !slots.is_empty() && slots_almost_equal(slots, base) {
                    slots.clear();
                    changed = true;
                }
            }
        }
        changed
    }

    fn to_json_fields(&self) -> Vec<(String, Json)> {
        vec![
            ("with_ball".to_string(), self.with_ball.to_json()),
            ("without_ball".to_string(), self.without_ball.to_json()),
        ]
    }
}

impl Jsonable for FormationContexts {
    fn to_json(&self) -> Json {
        Json::Obj(self.to_json_fields())
    }

    fn from_json(j: &Json) -> Result<Self, String> {
        // Tolerante: cada variante es opcional para poder crecer sin romper saves.
        let with_ball = match j.get("with_ball") {
            Some(value) => Vec::<FormationSlot>::from_json(value)?,
            None => Vec::new(),
        };
        let without_ball = match j.get("without_ball") {
            Some(value) => Vec::<FormationSlot>::from_json(value)?,
            None => Vec::new(),
        };
        Ok(Self {
            with_ball,
            without_ball,
        })
    }
}

fn slots_almost_equal(a: &[FormationSlot], b: &[FormationSlot]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.position == b.position && (a.x - b.x).abs() <= 1e-4 && (a.y - b.y).abs() <= 1e-4
        })
}

impl FormationSlot {
    /// Distancia euclidiana en coordenadas normalizadas.
    pub fn distance(&self, other: &FormationSlot) -> f32 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    /// `true` si el puesto está dentro de la cancha con `margin` de margen.
    pub fn is_inside_pitch(&self, margin: f32) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.x >= margin
            && self.x <= 1.0 - margin
            && self.y >= margin
            && self.y <= 1.0 - margin
    }

    /// Copia del puesto acotada a la cancha.
    pub fn clamped(&self, margin: f32) -> FormationSlot {
        let clamp = |value: f32| {
            if value.is_finite() {
                value.clamp(margin, 1.0 - margin)
            } else {
                0.5
            }
        };
        FormationSlot {
            position: self.position,
            x: clamp(self.x),
            y: clamp(self.y),
        }
    }

    /// Acota el puesto en el lugar.
    pub fn clamp(&mut self, margin: f32) {
        *self = self.clamped(margin);
    }

    /// Copia del puesto desplazada `(dx, dy)` y acotada a la cancha.
    pub fn moved(&self, dx: f32, dy: f32, margin: f32) -> FormationSlot {
        FormationSlot {
            position: self.position,
            x: self.x + dx,
            y: self.y + dy,
        }
        .clamped(margin)
    }
}

impl Formation {
    // -----------------------------------------------------------------------
    // Contextos
    // -----------------------------------------------------------------------

    /// Puestos del contexto pedido (la base si la variante está vacía).
    pub fn context_slots(&self, context: FormationContext) -> &[FormationSlot] {
        match self.contexts.get(context) {
            Some(slots) => slots,
            None => &self.slots,
        }
    }

    /// Puestos editables del contexto: materializa la variante desde la base.
    pub fn context_slots_mut(&mut self, context: FormationContext) -> &mut Vec<FormationSlot> {
        let base = self.slots.clone();
        match self.contexts.get_mut(context) {
            Some(slots) => {
                if slots.is_empty() {
                    *slots = base;
                }
                slots
            }
            None => &mut self.slots,
        }
    }

    pub fn context_len(&self, context: FormationContext) -> usize {
        self.context_slots(context).len()
    }

    /// `true` si el contexto tiene variante propia guardada.
    pub fn has_context_override(&self, context: FormationContext) -> bool {
        self.contexts.get(context).is_some()
    }

    /// Reemplaza los puestos de un contexto. Devuelve `false` para inicio.
    pub fn set_context_slots(
        &mut self,
        context: FormationContext,
        slots: Vec<FormationSlot>,
    ) -> bool {
        self.contexts.set(context, slots)
    }

    /// Vuelve a dejar el contexto usando la base. Devuelve `false` para inicio.
    pub fn reset_context(&mut self, context: FormationContext) -> bool {
        self.contexts.clear(context)
    }

    /// Descarta variantes idénticas a la base (mantiene el JSON chico).
    /// Devuelve `true` si borró alguna.
    pub fn prune_contexts(&mut self) -> bool {
        self.contexts.prune(&self.slots)
    }

    /// Carga un preset en la base y reinicia los tres contextos a esa base.
    /// Devuelve `false` si el preset no existe.
    pub fn set_preset(&mut self, name: &str) -> bool {
        let Some(preset) = Formation::preset(name) else {
            return false;
        };
        *self = preset;
        true
    }

    // -----------------------------------------------------------------------
    // Edición de puestos
    // -----------------------------------------------------------------------

    /// Puesto `index` del contexto, acotado a la cancha.
    pub fn slot(&self, context: FormationContext, index: usize) -> Option<&FormationSlot> {
        self.context_slots(context).get(index)
    }

    /// Puesto `index` del contexto, listo para editar.
    pub fn slot_mut(
        &mut self,
        context: FormationContext,
        index: usize,
    ) -> Option<&mut FormationSlot> {
        self.context_slots_mut(context).get_mut(index)
    }

    /// Desplaza el puesto `index` del contexto, acotando a la cancha.
    /// Devuelve la posición resultante.
    pub fn move_slot(
        &mut self,
        context: FormationContext,
        index: usize,
        dx: f32,
        dy: f32,
    ) -> Option<(f32, f32)> {
        let slot = self.slot_mut(context, index)?;
        slot.x = (slot.x + dx).clamp(PITCH_MARGIN, 1.0 - PITCH_MARGIN);
        slot.y = (slot.y + dy).clamp(PITCH_MARGIN, 1.0 - PITCH_MARGIN);
        Some((slot.x, slot.y))
    }

    /// Coloca el puesto `index` en `(x, y)` acotado a la cancha.
    /// Devuelve la posición resultante.
    pub fn place_slot(
        &mut self,
        context: FormationContext,
        index: usize,
        x: f32,
        y: f32,
    ) -> Option<(f32, f32)> {
        let slot = self.slot_mut(context, index)?;
        let clamped = FormationSlot {
            position: slot.position,
            x,
            y,
        }
        .clamped(PITCH_MARGIN);
        slot.x = clamped.x;
        slot.y = clamped.y;
        Some((slot.x, slot.y))
    }

    /// Distancia entre los dos puestos más cercanos del contexto.
    pub fn min_distance(&self, context: FormationContext) -> Option<f32> {
        self.closest_pair(context).map(|(_, _, distance)| distance)
    }

    /// Par de puestos más cercanos: `(a, b, distancia)`.
    pub fn closest_pair(&self, context: FormationContext) -> Option<(usize, usize, f32)> {
        let slots = self.context_slots(context);
        let mut best: Option<(usize, usize, f32)> = None;
        for a in 0..slots.len() {
            for b in (a + 1)..slots.len() {
                let distance = slots[a].distance(&slots[b]);
                if best.map_or(true, |(_, _, d)| distance < d) {
                    best = Some((a, b, distance));
                }
            }
        }
        best
    }

    /// Pares de puestos demasiado juntos: `(a, b, distancia)`.
    pub fn overlapping_pairs(&self, context: FormationContext) -> Vec<(usize, usize, f32)> {
        let slots = self.context_slots(context);
        let mut pairs = Vec::new();
        for a in 0..slots.len() {
            for b in (a + 1)..slots.len() {
                let distance = slots[a].distance(&slots[b]);
                if distance < MIN_SLOT_DISTANCE {
                    pairs.push((a, b, distance));
                }
            }
        }
        pairs
    }

    // -----------------------------------------------------------------------
    // Validación
    // -----------------------------------------------------------------------

    /// Problemas del contexto (vacío = alineación válida).
    pub fn validate_context(&self, context: FormationContext) -> Vec<String> {
        let slots = self.context_slots(context);
        let mut problems = Vec::new();
        if slots.len() != FORMATION_SLOTS {
            problems.push(format!(
                "{}: se necesitan {FORMATION_SLOTS} puestos y hay {}",
                context.label(),
                slots.len()
            ));
        }
        let goalkeepers = slots
            .iter()
            .filter(|slot| slot.position.is_goalkeeper())
            .count();
        if goalkeepers == 0 {
            problems.push(format!("{}: falta el arquero", context.label()));
        } else if goalkeepers > 1 {
            problems.push(format!(
                "{}: hay {goalkeepers} arqueros y debe haber uno",
                context.label()
            ));
        }
        for (index, slot) in slots.iter().enumerate() {
            if !slot.is_inside_pitch(PITCH_MARGIN) {
                problems.push(format!(
                    "{}: el puesto #{} está fuera de la cancha ({:.2}, {:.2})",
                    context.label(),
                    index + 1,
                    slot.x,
                    slot.y
                ));
            }
        }
        for (a, b, distance) in self.overlapping_pairs(context) {
            problems.push(format!(
                "{}: los puestos #{} y #{} se superponen (distancia {distance:.2} < {MIN_SLOT_DISTANCE:.2})",
                context.label(),
                a + 1,
                b + 1
            ));
        }
        problems
    }

    /// Problemas de todos los contextos: la base siempre, y las variantes sólo
    /// si existen (una variante vacía es válida porque usa la base).
    pub fn validate_all(&self) -> Vec<(FormationContext, String)> {
        let mut problems = Vec::new();
        for context in FormationContext::ALL {
            if context != FormationContext::Kickoff && !self.has_context_override(context) {
                continue;
            }
            for problem in self.validate_context(context) {
                problems.push((context, problem));
            }
        }
        problems
    }

    /// `true` si la base y todas las variantes guardadas son válidas.
    pub fn is_valid(&self) -> bool {
        self.validate_all().is_empty()
    }

    /// Resumen corto para la UI: `4-3-3 · Con pelota · 11 puestos`.
    pub fn context_summary(&self, context: FormationContext) -> String {
        format!(
            "{} · {} · {} puestos",
            self.name,
            context.label(),
            self.context_len(context)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Position;

    fn formation() -> Formation {
        Formation::preset("4-3-3").expect("4-3-3")
    }

    #[test]
    fn contexts_default_to_the_base_formation() {
        let formation = formation();
        for context in FormationContext::ALL {
            assert_eq!(formation.context_slots(context), formation.slots.as_slice());
            assert!(!formation.has_context_override(context));
        }
        assert!(formation.contexts.is_empty());
        assert!(formation.is_valid());
    }

    #[test]
    fn editing_a_context_materializes_only_that_variant() {
        let mut formation = formation();
        formation.move_slot(FormationContext::WithBall, 1, 0.1, 0.0);
        assert!(formation.has_context_override(FormationContext::WithBall));
        assert!(!formation.has_context_override(FormationContext::WithoutBall));
        assert_eq!(
            formation.context_len(FormationContext::WithBall),
            FORMATION_SLOTS
        );
        assert_ne!(
            formation.context_slots(FormationContext::WithBall),
            formation.slots.as_slice()
        );
        // La base no se tocó.
        assert_eq!(
            formation.context_slots(FormationContext::Kickoff),
            formation.slots.as_slice()
        );
    }

    #[test]
    fn preset_reapplies_to_every_context() {
        let mut formation = formation();
        formation.move_slot(FormationContext::WithBall, 0, 0.2, 0.0);
        formation.move_slot(FormationContext::WithoutBall, 2, 0.0, 0.2);
        assert!(formation.set_preset("4-4-2"));
        assert_eq!(formation.name, "4-4-2");
        assert!(formation.contexts.is_empty());
        let preset = Formation::preset("4-4-2").unwrap();
        for context in FormationContext::ALL {
            assert_eq!(formation.context_slots(context), preset.slots.as_slice());
        }
        assert!(!formation.set_preset("no-existe"));
    }

    #[test]
    fn moving_clamps_to_the_pitch() {
        let mut formation = formation();
        formation.place_slot(FormationContext::Kickoff, 0, -5.0, 9.0);
        let slot = &formation.slots[0];
        assert_eq!(slot.x, PITCH_MARGIN);
        assert_eq!(slot.y, 1.0 - PITCH_MARGIN);
        formation.move_slot(FormationContext::Kickoff, 0, 1.0, -2.0);
        let slot = &formation.slots[0];
        assert_eq!(slot.x, 1.0 - PITCH_MARGIN);
        assert_eq!(slot.y, PITCH_MARGIN);
    }

    #[test]
    fn validation_detects_overlaps_and_out_of_bounds() {
        let mut formation = formation();
        assert!(formation
            .validate_context(FormationContext::Kickoff)
            .is_empty());
        // Puesto 1 encima del 0.
        let (x, y) = (formation.slots[0].x, formation.slots[0].y);
        formation.place_slot(FormationContext::Kickoff, 1, x, y);
        let problems = formation.validate_context(FormationContext::Kickoff);
        assert!(
            problems.iter().any(|p| p.contains("se superponen")),
            "{problems:?}"
        );
        // Fuerza un puesto fuera de la cancha saltándose el clamp.
        formation.slots[2].x = 1.5;
        let problems = formation.validate_context(FormationContext::Kickoff);
        assert!(
            problems.iter().any(|p| p.contains("fuera de la cancha")),
            "{problems:?}"
        );
        assert!(!formation.is_valid());
    }

    #[test]
    fn validation_checks_count_and_goalkeeper() {
        let mut formation = formation();
        formation.slots.pop();
        let problems = formation.validate_context(FormationContext::Kickoff);
        assert!(
            problems.iter().any(|p| p.contains("11 puestos")),
            "{problems:?}"
        );
        formation.slots[0].position = Position::Cb;
        let problems = formation.validate_context(FormationContext::Kickoff);
        assert!(
            problems.iter().any(|p| p.contains("falta el arquero")),
            "{problems:?}"
        );
    }

    #[test]
    fn all_presets_are_valid_in_every_context() {
        for name in Formation::preset_names() {
            let formation = Formation::preset(name).unwrap();
            for context in FormationContext::ALL {
                assert!(
                    formation.validate_context(context).is_empty(),
                    "{name} {context:?}: {:?}",
                    formation.validate_context(context)
                );
            }
        }
    }

    #[test]
    fn legacy_json_without_contexts_still_loads() {
        let json = crate::jsonable::Json::Obj(vec![
            ("name".into(), Json::Str("4-3-3".into())),
            ("slots".into(), formation().slots.to_json()),
        ]);
        let loaded = Formation::from_json(&json).unwrap();
        assert_eq!(loaded.name, "4-3-3");
        assert_eq!(loaded.slots.len(), FORMATION_SLOTS);
        assert!(loaded.contexts.is_empty());
        // El JSON original sigue siendo byte a byte el mismo al re-serializar.
        assert_eq!(
            loaded.to_json().to_string_compact(),
            json.to_string_compact()
        );
    }

    #[test]
    fn formation_json_roundtrips_with_context_variants() {
        let mut formation = formation();
        formation.move_slot(FormationContext::WithBall, 1, 0.05, 0.03);
        formation.move_slot(FormationContext::WithoutBall, 2, -0.04, 0.02);
        let json = formation.to_json();
        assert!(json.get("contexts").is_some());
        let back = Formation::from_json(&json).unwrap();
        assert_eq!(formation, back);
        assert!(back.has_context_override(FormationContext::WithBall));
        assert!(back.has_context_override(FormationContext::WithoutBall));
    }

    #[test]
    fn contexts_json_is_lenient_with_missing_variants() {
        let json = Json::Obj(vec![("with_ball".into(), formation().slots.to_json())]);
        let contexts = FormationContexts::from_json(&json).unwrap();
        assert_eq!(contexts.with_ball.len(), FORMATION_SLOTS);
        assert!(contexts.without_ball.is_empty());
        let empty = FormationContexts::from_json(&Json::Obj(Vec::new())).unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn prune_drops_variants_equal_to_the_base() {
        let mut formation = formation();
        formation.context_slots_mut(FormationContext::WithBall);
        assert!(formation.has_context_override(FormationContext::WithBall));
        assert!(formation.prune_contexts());
        assert!(!formation.has_context_override(FormationContext::WithBall));
        assert!(!formation.prune_contexts());
    }

    #[test]
    fn context_cycle_wraps_in_both_directions() {
        assert_eq!(FormationContext::Kickoff.next(), FormationContext::WithBall);
        assert_eq!(
            FormationContext::WithoutBall.next(),
            FormationContext::Kickoff
        );
        assert_eq!(
            FormationContext::Kickoff.prev(),
            FormationContext::WithoutBall
        );
        for (index, context) in FormationContext::ALL.iter().enumerate() {
            assert_eq!(context.index(), index);
            assert_eq!(FormationContext::from_index(index), *context);
            assert!(!context.label().is_empty());
            let json_name = match context {
                FormationContext::Kickoff => "Kickoff",
                FormationContext::WithBall => "WithBall",
                FormationContext::WithoutBall => "WithoutBall",
            };
            assert_eq!(context.to_json().as_str(), Some(json_name));
        }
    }

    #[test]
    fn slots_keep_their_position_when_moved() {
        let mut formation = formation();
        let position = formation.slots[5].position;
        formation.move_slot(FormationContext::Kickoff, 5, 0.01, 0.01);
        assert_eq!(formation.slots[5].position, position);
        let extra = FormationSlot {
            position,
            x: 0.5,
            y: 0.5,
        };
        assert!(extra.is_inside_pitch(PITCH_MARGIN));
        assert_eq!(extra.clamped(PITCH_MARGIN), extra);
        assert!((extra.distance(&extra) - 0.0).abs() < f32::EPSILON);
    }
}
