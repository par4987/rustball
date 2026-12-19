//! Menú de sustituciones en partido: filas por jugador, encaje de puesto y
//! ubicación en la mini cancha.
//!
//! Este crate no dibuja. [`SubsPlayer`] arma lo que muestra cada fila (dorsal,
//! nombre, puesto, OVR, energía y marcas), [`evaluate`] decide si el cambio es
//! válido y si mejora el encaje de puesto, y [`SubsLayout`] reparte el panel
//! entre la lista y la cancha chica, con hit-test para el mouse. `rb-app` lo
//! pinta y lo conecta al motor.

use rb_data::Position;

/// Rectángulo `(x, y, ancho, alto)` en píxeles de pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SubsRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl SubsRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    /// Punto dentro del rectángulo (`x` inclusivo, borde derecho exclusivo).
    pub fn contains(&self, x: i32, y: i32) -> bool {
        !self.is_empty()
            && x >= self.x
            && x < self.right()
            && y >= self.y
            && y < self.bottom()
    }

    /// Si dos rectángulos comparten algún píxel.
    pub fn overlaps(&self, other: &SubsRect) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// Copia del rectángulo encogida `margin` píxeles por lado (nunca negativa).
    pub fn inset(&self, margin: i32) -> Self {
        let margin = margin.max(0);
        Self::new(
            self.x + margin,
            self.y + margin,
            (self.w - margin * 2).max(0),
            (self.h - margin * 2).max(0),
        )
    }
}

/// Jugador listado en el menú de sustituciones.
///
/// Es lo que la fila necesita mostrar: no todo lo que sabe el motor.
#[derive(Debug, Clone, PartialEq)]
pub struct SubsPlayer {
    pub number: u8,
    pub name: String,
    /// Puesto natural declarado.
    pub position: Position,
    /// Puestos alternativos (posiciones múltiples de `rb-data`).
    pub secondary: Vec<Position>,
    pub overall: u8,
    /// Energía restante 0..1.
    pub stamina: f32,
    pub yellow: bool,
    /// Lesión: 0 sano, 1 leve, 2 grave.
    pub injury: u8,
    /// Slot de formación que ocupa (sólo si está en cancha).
    pub slot: Option<usize>,
}

impl SubsPlayer {
    /// Jugador sano, sin tarjeta y con energía completa.
    pub fn new(number: u8, name: &str, position: Position, overall: u8) -> Self {
        Self {
            number,
            name: name.to_string(),
            position,
            secondary: Vec::new(),
            overall,
            stamina: 1.0,
            yellow: false,
            injury: 0,
            slot: None,
        }
    }

    pub fn is_goalkeeper(&self) -> bool {
        self.position.is_goalkeeper()
    }

    pub fn is_injured(&self) -> bool {
        self.injury > 0
    }

    /// Debe salir sí o sí (lesión grave).
    pub fn must_leave(&self) -> bool {
        self.injury >= 2
    }

    /// Energía redondeada a porcentaje entero.
    pub fn stamina_percent(&self) -> u32 {
        (self.stamina.clamp(0.0, 1.0) * 100.0).round() as u32
    }

    /// Puesto natural seguido de los alternativos, sin repetir: `CMF/AMF/DMF`.
    pub fn positions_label(&self) -> String {
        let mut out = self.position.short().to_string();
        for position in &self.secondary {
            if *position != self.position && !out.split('/').any(|part| part == position.short()) {
                out.push('/');
                out.push_str(position.short());
            }
        }
        out
    }

    /// Marcas de la fila: tarjeta amarilla y lesión (`Y`, `L`, `L!`).
    pub fn marks(&self) -> String {
        let mut out = String::new();
        if self.yellow {
            out.push('Y');
        }
        match self.injury {
            0 => {}
            1 => out.push('L'),
            _ => out.push_str("L!"),
        }
        out
    }

    /// Encaje en un puesto: overall más los bonuses de posición.
    pub fn fit(&self, slot: Position) -> i32 {
        fit_score(self.overall, self.position, &self.secondary, slot)
    }
}

/// Encaje de un jugador en un puesto.
///
/// El puesto natural suma más que un alternativo y el arquero en el arco pesa
/// aparte: es el mismo criterio que usa [`crate::lineup::position_fit`], pero
/// sobre los datos que llegan al partido (sin el `Player` de `rb-data`).
pub fn fit_score(overall: u8, position: Position, secondary: &[Position], slot: Position) -> i32 {
    let mut score = overall as i32;
    if position == slot {
        score += 6;
    } else if secondary.contains(&slot) {
        score += 3;
    }
    if slot.is_goalkeeper() {
        if position.is_goalkeeper() {
            score += 25;
        } else if secondary.iter().any(|p| p.is_goalkeeper()) {
            score += 12;
        }
    }
    score
}

/// Resultado de evaluar un cambio en el puesto que se cubre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubsVerdict {
    /// El que entra es arquero y el puesto no: ya hay uno en cancha.
    KeeperOnlyForKeeper,
    /// Válido y mejora el encaje por puesto.
    Improves { delta: i32 },
    /// Válido pero el encaje queda parecido.
    Similar { delta: i32 },
    /// Válido pero empeora el encaje.
    Worsens { delta: i32 },
}

impl SubsVerdict {
    /// El cambio se puede hacer.
    pub fn valid(self) -> bool {
        !matches!(self, Self::KeeperOnlyForKeeper)
    }

    /// Diferencia de encaje entre el que entra y el que sale.
    pub fn delta(self) -> i32 {
        match self {
            Self::KeeperOnlyForKeeper => 0,
            Self::Improves { delta } | Self::Similar { delta } | Self::Worsens { delta } => delta,
        }
    }

    /// Texto corto para la columna derecha de la fila (`+8`, `-4`, `=`, `!!`).
    pub fn short(self) -> String {
        match self {
            Self::KeeperOnlyForKeeper => "!!".to_string(),
            Self::Improves { delta } => format!("{delta:+}"),
            Self::Similar { delta } => format!("{delta:+}"),
            Self::Worsens { delta } => format!("{delta:+}"),
        }
    }

    /// Explicación completa para el panel al costado de la cancha.
    pub fn label(self) -> String {
        match self {
            Self::KeeperOnlyForKeeper => {
                "INVALIDO: el arquero del banco solo entra por el arquero".to_string()
            }
            Self::Improves { delta } => format!("MEJORA EL ENCAJE DE PUESTO ({delta:+})"),
            Self::Similar { delta } => format!("ENCAJE SIMILAR ({delta:+})"),
            Self::Worsens { delta } => format!("EMPEORA EL ENCAJE DE PUESTO ({delta:+})"),
        }
    }
}

/// Evalúa el cambio de `out` por `incoming` en `slot` (el puesto que se cubre).
pub fn evaluate(out: &SubsPlayer, incoming: &SubsPlayer, slot: Position) -> SubsVerdict {
    // El motor rechaza un arquero del banco por un jugador de campo si ya hay
    // un arquero en cancha: se avisa antes de intentarlo.
    if incoming.is_goalkeeper() && !slot.is_goalkeeper() && !out.is_goalkeeper() {
        return SubsVerdict::KeeperOnlyForKeeper;
    }
    let delta = incoming.fit(slot) - out.fit(slot);
    if delta >= 3 {
        SubsVerdict::Improves { delta }
    } else if delta <= -3 {
        SubsVerdict::Worsens { delta }
    } else {
        SubsVerdict::Similar { delta }
    }
}

/// Recorta un texto a `width` caracteres (cuenta caracteres, no bytes).
fn truncate_chars(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.to_string()
    } else {
        text.chars().take(width).collect()
    }
}

/// Fila de la lista como texto de ancho fijo.
///
/// `fit` es el veredicto contra el puesto que se cubre; se omite en la lista
/// de quién sale, donde todavía no hay destino elegido.
pub fn row_text(player: &SubsPlayer, fit: Option<SubsVerdict>) -> String {
    let fit = match fit {
        Some(verdict) => format!("{:<3}", verdict.short()),
        None => "   ".to_string(),
    };
    format!(
        "#{:>2} {:<10} {:<7} {:>2} {:>3}% {} {}",
        player.number,
        truncate_chars(&player.name, 10),
        truncate_chars(&player.positions_label(), 7),
        player.overall,
        player.stamina_percent(),
        fit,
        player.marks(),
    )
    .trim_end()
    .to_string()
}

/// Zona del panel de sustituciones bajo el cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubsHit {
    /// Fila visible de la lista.
    Row(usize),
    /// Cancha chica.
    Pitch,
    /// Ficha de quién sale.
    OutCard,
    /// Ficha de quién entra.
    InCard,
    /// Veredicto del cambio.
    Verdict,
}

/// Reparto del panel de sustituciones: lista a la izquierda, cancha y fichas a
/// la derecha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubsLayout {
    /// Área útil completa (lo que deja el encabezado del menú).
    pub panel: SubsRect,
    /// Leyenda de la lista (encabezado de columnas).
    pub header: SubsRect,
    /// Zona de filas.
    pub list: SubsRect,
    pub row_height: i32,
    /// Filas que entran a la vez.
    pub visible_rows: usize,
    /// Cancha chica orientada a lo largo (arco propio a la izquierda).
    pub pitch: SubsRect,
    /// Leyenda de colores de la cancha.
    pub legend: SubsRect,
    /// Ficha de quién sale.
    pub out_card: SubsRect,
    /// Ficha de quién entra.
    pub in_card: SubsRect,
    /// Veredicto del encaje.
    pub verdict: SubsRect,
}

impl SubsLayout {
    /// Reparte `panel` para `rows` filas (las que haya) en el menú de
    /// sustituciones.
    pub fn new(panel: SubsRect, rows: usize) -> Self {
        let gap = 16;
        // La cancha se lleva algo más de un tercio y nunca aplasta la lista.
        let right_w = ((panel.w * 36) / 100).clamp(220, 360);
        let list_w = (panel.w - right_w - gap).max(80);
        let header_h = 12;
        let row_height = 26;
        let list = SubsRect::new(panel.x, panel.y + header_h + 4, list_w, panel.h - header_h - 4);
        let capacity = (list.h / row_height).max(1) as usize;
        let visible_rows = rows.clamp(1, capacity);

        let pitch_h = ((right_w as f32 * 68.0 / 105.0) as i32).clamp(80, panel.h / 2);
        let right_x = panel.x + list_w + gap;
        let pitch = SubsRect::new(right_x, panel.y, right_w, pitch_h);
        let legend = SubsRect::new(right_x, pitch.bottom() + 4, right_w, 10);
        let card_h = 34;
        let out_card = SubsRect::new(right_x, legend.bottom() + 8, right_w, card_h);
        let in_card = SubsRect::new(right_x, out_card.bottom() + 6, right_w, card_h);
        let verdict = SubsRect::new(
            right_x,
            in_card.bottom() + 6,
            right_w,
            (panel.bottom() - (in_card.bottom() + 6)).max(0),
        );
        Self {
            panel,
            header: SubsRect::new(panel.x, panel.y, list_w, header_h),
            list,
            row_height,
            visible_rows,
            pitch,
            legend,
            out_card,
            in_card,
            verdict,
        }
    }

    /// Rectángulo de una fila de la lista.
    pub fn row(&self, index: usize) -> SubsRect {
        SubsRect::new(
            self.list.x,
            self.list.y + index as i32 * self.row_height,
            self.list.w,
            self.row_height,
        )
    }

    /// Fila que se ve primero con el cursor dado (misma ventana que el menú).
    pub fn window_start(&self, cursor: usize, total: usize) -> usize {
        if total <= self.visible_rows {
            0
        } else {
            let half = self.visible_rows / 2;
            cursor
                .saturating_sub(half)
                .min(total - self.visible_rows)
        }
    }

    /// Qué zona hay bajo el punto `(x, y)`.
    pub fn hit(&self, x: i32, y: i32, rows: usize) -> Option<SubsHit> {
        for index in 0..self.visible_rows.min(rows) {
            if self.row(index).contains(x, y) {
                return Some(SubsHit::Row(index));
            }
        }
        if self.pitch.contains(x, y) {
            return Some(SubsHit::Pitch);
        }
        if self.out_card.contains(x, y) {
            return Some(SubsHit::OutCard);
        }
        if self.in_card.contains(x, y) {
            return Some(SubsHit::InCard);
        }
        if self.verdict.contains(x, y) {
            return Some(SubsHit::Verdict);
        }
        None
    }

    /// Proyección de una posición normalizada de la formación (`x` 0..1 a lo
    /// largo, `y` 0..1 a lo ancho) a píxeles dentro de la cancha.
    pub fn pitch_point(&self, x: f32, y: f32) -> (i32, i32) {
        let x = x.clamp(0.0, 1.0);
        let y = y.clamp(0.0, 1.0);
        (
            self.pitch.x + (x * self.pitch.w as f32).round() as i32,
            self.pitch.y + (y * self.pitch.h as f32).round() as i32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(number: u8, name: &str, position: Position, overall: u8) -> SubsPlayer {
        SubsPlayer::new(number, name, position, overall)
    }

    #[test]
    fn positions_label_lists_primary_then_secondary_without_repeats() {
        let mut p = player(8, "ENZO", Position::Cmf, 84);
        assert_eq!(p.positions_label(), "CMF");
        p.secondary = vec![Position::Amf, Position::Cmf, Position::Dmf, Position::Amf];
        assert_eq!(p.positions_label(), "CMF/AMF/DMF");
    }

    #[test]
    fn marks_show_yellow_and_injury() {
        let mut p = player(4, "CB", Position::Cb, 70);
        assert_eq!(p.marks(), "");
        p.yellow = true;
        assert_eq!(p.marks(), "Y");
        p.injury = 1;
        assert_eq!(p.marks(), "YL");
        p.injury = 2;
        assert_eq!(p.marks(), "YL!");
        assert!(p.is_injured());
        assert!(p.must_leave());
    }

    #[test]
    fn stamina_percent_is_bounded_and_rounded() {
        let mut p = player(1, "GK", Position::Gk, 80);
        assert_eq!(p.stamina_percent(), 100);
        p.stamina = 0.876;
        assert_eq!(p.stamina_percent(), 88);
        p.stamina = -2.0;
        assert_eq!(p.stamina_percent(), 0);
        p.stamina = 7.0;
        assert_eq!(p.stamina_percent(), 100);
    }

    #[test]
    fn fit_rewards_the_natural_position_and_the_keeper_in_goal() {
        let natural = fit_score(80, Position::Cb, &[], Position::Cb);
        let secondary = fit_score(80, Position::Cb, &[Position::Cmf], Position::Cmf);
        let foreign = fit_score(80, Position::Cb, &[], Position::Cf);
        assert!(natural > secondary && secondary > foreign);
        // Un arquero en el arco pesa mucho más que un jugador de campo ahí.
        let keeper = fit_score(70, Position::Gk, &[], Position::Gk);
        let field = fit_score(70, Position::Cb, &[], Position::Gk);
        assert!(keeper > field + 20);
    }

    #[test]
    fn evaluate_marks_an_incoming_keeper_as_invalid_for_a_field_slot() {
        let out = player(10, "CF", Position::Cf, 82);
        let mut incoming = player(1, "GK", Position::Gk, 78);
        incoming.secondary.clear();
        let verdict = evaluate(&out, &incoming, Position::Cf);
        assert_eq!(verdict, SubsVerdict::KeeperOnlyForKeeper);
        assert!(!verdict.valid());
        assert_eq!(verdict.short(), "!!");
        assert!(verdict.label().contains("arquero"));

        // Por el arquero sí vale.
        let out = player(1, "GK", Position::Gk, 78);
        let verdict = evaluate(&out, &incoming, Position::Gk);
        assert!(verdict.valid());
    }

    #[test]
    fn evaluate_compares_the_fit_of_both_players() {
        let out = player(9, "CF", Position::Cf, 70);
        let better = player(19, "SS", Position::Ss, 85);
        let slot = Position::Cf;
        let verdict = evaluate(&out, &better, slot);
        assert!(matches!(verdict, SubsVerdict::Improves { .. }));
        assert!(verdict.delta() > 0);
        assert!(verdict.label().contains("MEJORA"));

        let worse = player(20, "CB", Position::Cb, 60);
        let verdict = evaluate(&out, &worse, slot);
        assert!(matches!(verdict, SubsVerdict::Worsens { .. }));
        assert!(verdict.delta() < 0);
    }

    #[test]
    fn row_text_is_fixed_width_and_shows_every_field() {
        let mut p = player(7, "CRISTIANO", Position::Cf, 91);
        p.stamina = 0.87;
        p.yellow = true;
        let plain = row_text(&p, None);
        assert!(plain.starts_with("# 7 CRISTIANO "), "{plain}");
        assert!(plain.contains("CF"), "{plain}");
        assert!(plain.contains("91"), "{plain}");
        assert!(plain.contains("87%"), "{plain}");
        assert!(plain.ends_with('Y'), "{plain}");

        let with_fit = row_text(&p, Some(SubsVerdict::Improves { delta: 8 }));
        assert!(with_fit.contains("+8"), "{with_fit}");
        // La columna del veredicto no corre las marcas del final.
        assert!(with_fit.ends_with('Y'), "{with_fit}");
    }

    #[test]
    fn layout_keeps_every_part_inside_the_panel_and_non_overlapping() {
        let panel = SubsRect::new(224, 208, 832, 364);
        let layout = SubsLayout::new(panel, 18);
        for rect in [
            layout.header,
            layout.list,
            layout.pitch,
            layout.legend,
            layout.out_card,
            layout.in_card,
            layout.verdict,
        ] {
            assert!(
                rect.x >= panel.x
                    && rect.y >= panel.y
                    && rect.right() <= panel.right()
                    && rect.bottom() <= panel.bottom(),
                "zona fuera del panel: {rect:?}"
            );
        }
        assert!(!layout.list.overlaps(&layout.pitch));
        assert!(!layout.pitch.overlaps(&layout.out_card));
        assert!(!layout.out_card.overlaps(&layout.in_card));
        assert!(!layout.in_card.overlaps(&layout.verdict));
        assert_eq!(layout.visible_rows, 13, "364 - 16 = 348 / 26 = 13 filas");
    }

    #[test]
    fn row_hit_test_round_trips() {
        let panel = SubsRect::new(0, 0, 800, 300);
        let layout = SubsLayout::new(panel, 6);
        for index in 0..6 {
            let (x, y) = layout.row(index).center();
            assert_eq!(layout.hit(x, y, 6), Some(SubsHit::Row(index)));
        }
        assert_eq!(layout.hit(-5, -5, 6), None);
        let (x, y) = layout.pitch.center();
        assert_eq!(layout.hit(x, y, 6), Some(SubsHit::Pitch));
    }

    #[test]
    fn hit_ignores_rows_beyond_the_items() {
        let layout = SubsLayout::new(SubsRect::new(0, 0, 800, 300), 10);
        let (x, y) = layout.row(3).center();
        assert_eq!(layout.hit(x, y, 2), None);
        assert_eq!(layout.hit(x, y, 10), Some(SubsHit::Row(3)));
    }

    #[test]
    fn pitch_projection_maps_the_corners_into_the_rect() {
        let layout = SubsLayout::new(SubsRect::new(0, 0, 800, 300), 5);
        let (x0, y0) = layout.pitch_point(0.0, 0.0);
        let (x1, y1) = layout.pitch_point(1.0, 1.0);
        assert_eq!((x0, y0), (layout.pitch.x, layout.pitch.y));
        assert_eq!((x1, y1), (layout.pitch.right(), layout.pitch.bottom()));
        let (cx, cy) = layout.pitch_point(0.5, 0.5);
        assert_eq!((cx, cy), layout.pitch.center());
        // Fuera de rango se acota.
        assert_eq!(layout.pitch_point(-1.0, 2.0), (x0, y1));
    }

    #[test]
    fn window_start_centers_the_cursor_and_never_overflows() {
        let layout = SubsLayout::new(SubsRect::new(0, 0, 800, 300), 20);
        assert_eq!(layout.window_start(0, 5), 0);
        assert_eq!(layout.window_start(0, 20), 0);
        assert_eq!(layout.window_start(10, 20), 10 - layout.visible_rows / 2);
        assert_eq!(layout.window_start(19, 20), 20 - layout.visible_rows);
        assert_eq!(layout.window_start(0, 0), 0);
    }
}
