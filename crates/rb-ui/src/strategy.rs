//! Pantalla Estrategia unificada de la pausa: pestañas y su layout.
//!
//! Reemplaza las cinco entradas sueltas del menú de pausa (sustituciones,
//! táctica rápida, estrategia completa, formación y alineación) por una sola
//! pantalla con pestañas internas. Este módulo es la parte pura: qué pestañas
//! hay, qué texto lleva cada una y dónde caen en pantalla para el dibujo y el
//! hit-test del mouse.

use rb_core::math::{Rect, Vec2};

/// Pestaña de la pantalla Estrategia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrategyTab {
    /// Formación, alineación, banco y capitán.
    OnceInicial,
    /// Cambios durante el partido.
    Subs,
    /// Instrucciones del equipo (estilo, presión, ritmo, marcaje…).
    Instructions,
    /// Deberes y órdenes de cada jugador.
    Orders,
    /// Balón parado: ejecutores, roles y jugadas preparadas.
    SetPiece,
}

impl StrategyTab {
    /// Las cinco pestañas, en el orden en que se muestran.
    pub const ALL: [StrategyTab; 5] = [
        StrategyTab::OnceInicial,
        StrategyTab::Subs,
        StrategyTab::Instructions,
        StrategyTab::Orders,
        StrategyTab::SetPiece,
    ];

    /// Índice dentro de [`StrategyTab::ALL`].
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|tab| *tab == self)
            .unwrap_or(0)
    }

    /// Pestaña siguiente (da la vuelta).
    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    /// Pestaña anterior (da la vuelta).
    pub fn prev(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    /// Nombre corto de la pestaña.
    pub fn label(self) -> &'static str {
        match self {
            StrategyTab::OnceInicial => "ONCE INICIAL",
            StrategyTab::Subs => "SUSTITUCIONES",
            StrategyTab::Instructions => "INSTRUCCIONES",
            StrategyTab::Orders => "ÓRDENES",
            StrategyTab::SetPiece => "BALÓN PARADO",
        }
    }

    /// Identificador sin espacios ni acentos, para nombres de archivo y claves.
    pub fn slug(self) -> &'static str {
        match self {
            StrategyTab::OnceInicial => "once_inicial",
            StrategyTab::Subs => "sustituciones",
            StrategyTab::Instructions => "instrucciones",
            StrategyTab::Orders => "ordenes",
            StrategyTab::SetPiece => "balon_parado",
        }
    }

    /// Qué se edita en la pestaña.
    pub fn title(self) -> &'static str {
        match self {
            StrategyTab::OnceInicial => "Formación, alineación, banco y capitán",
            StrategyTab::Subs => "Cambios y jugadores del banco",
            StrategyTab::Instructions => "Estilo, presión, ritmo y marcaje del equipo",
            StrategyTab::Orders => "Deberes y órdenes de cada jugador",
            StrategyTab::SetPiece => "Ejecutores, roles y jugadas preparadas",
        }
    }

    /// Ayuda contextual de la pestaña (teclas propias).
    pub fn hint(self) -> &'static str {
        match self {
            StrategyTab::OnceInicial => {
                "W/S elegir · Enter abrir · F formación y posiciones · Esc volver"
            }
            StrategyTab::Subs => {
                "W/S elegir · Enter pasar a quién entra · ←/→ cambiar de lado · Esc volver"
            }
            StrategyTab::Instructions => {
                "W/S elegir · A/D ajustar · Enter estrategia completa · Esc volver"
            }
            StrategyTab::Orders => "Enter abre el editor de órdenes · Esc volver",
            StrategyTab::SetPiece => "Enter abre el editor de balón parado · Esc volver",
        }
    }
}

/// Zona de la pantalla Estrategia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrategyHit {
    /// Pestaña de la barra superior.
    Tab(StrategyTab),
    /// Panel de contenido de la pestaña activa.
    Content,
    /// Pie de ayuda.
    Help,
}

/// Posiciones en pantalla de la pantalla Estrategia.
#[derive(Debug, Clone, PartialEq)]
pub struct StrategyLayout {
    /// Cada pestaña con su rectángulo.
    pub tabs: Vec<(StrategyTab, Rect)>,
    /// Panel de contenido debajo de las pestañas.
    pub content: Rect,
    /// Pie de ayuda contextual.
    pub help: Rect,
}

impl StrategyLayout {
    /// Alto de la barra de pestañas.
    pub const TAB_HEIGHT: i32 = 30;
    /// Separación entre pestañas.
    pub const TAB_GAP: i32 = 6;
    /// Alto del pie de ayuda.
    pub const HELP_HEIGHT: i32 = 18;

    /// Layout dentro de un área `(x, y, ancho, alto)`.
    ///
    /// Las cinco pestañas ocupan una fila completa; el contenido toma el resto
    /// salvo el pie de ayuda.
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        let count = StrategyTab::ALL.len() as i32;
        let width = width.max(120);
        let height = height.max(80);
        let tab_w = ((width - Self::TAB_GAP * (count - 1)) / count).max(24);
        let tabs: Vec<(StrategyTab, Rect)> = StrategyTab::ALL
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let left = x + index as i32 * (tab_w + Self::TAB_GAP);
                (
                    *tab,
                    Rect::new(
                        Vec2::new(left as f32, y as f32),
                        Vec2::new(
                            (left + tab_w) as f32,
                            (y + Self::TAB_HEIGHT) as f32,
                        ),
                    ),
                )
            })
            .collect();
        let content_top = y + Self::TAB_HEIGHT + 8;
        let content_bottom = (y + height - Self::HELP_HEIGHT - 4).max(content_top + 10);
        let content = Rect::new(
            Vec2::new(x as f32, content_top as f32),
            Vec2::new((x + width) as f32, content_bottom as f32),
        );
        let help = Rect::new(
            Vec2::new(x as f32, (content_bottom + 4) as f32),
            Vec2::new((x + width) as f32, (y + height) as f32),
        );
        Self {
            tabs,
            content,
            help,
        }
    }

    /// Rectángulo de una pestaña.
    pub fn tab(&self, tab: StrategyTab) -> Option<Rect> {
        self.tabs
            .iter()
            .find(|(candidate, _)| *candidate == tab)
            .map(|(_, rect)| *rect)
    }

    /// Hit-test del mouse.
    pub fn hit(&self, x: i32, y: i32) -> Option<StrategyHit> {
        let point = Vec2::new(x as f32, y as f32);
        for (tab, rect) in &self.tabs {
            if rect.contains(point) {
                return Some(StrategyHit::Tab(*tab));
            }
        }
        if self.content.contains(point) {
            return Some(StrategyHit::Content);
        }
        if self.help.contains(point) {
            return Some(StrategyHit::Help);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_cycle_in_both_directions() {
        for tab in StrategyTab::ALL {
            assert_eq!(tab.next().prev(), tab);
            assert_eq!(tab.prev().next(), tab);
            assert_eq!(StrategyTab::ALL[tab.index()], tab);
        }
        assert_eq!(StrategyTab::SetPiece.next(), StrategyTab::OnceInicial);
        assert_eq!(StrategyTab::OnceInicial.prev(), StrategyTab::SetPiece);
    }

    #[test]
    fn every_tab_has_text() {
        let mut labels = Vec::new();
        for tab in StrategyTab::ALL {
            assert!(!tab.label().is_empty());
            assert!(!tab.slug().is_empty());
            assert!(!tab.title().is_empty());
            assert!(!tab.hint().is_empty());
            labels.push(tab.label());
        }
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), StrategyTab::ALL.len());
        let mut slugs: Vec<&str> = StrategyTab::ALL.iter().map(|tab| tab.slug()).collect();
        slugs.sort_unstable();
        slugs.dedup();
        assert_eq!(slugs.len(), StrategyTab::ALL.len());
    }

    #[test]
    fn layout_keeps_tabs_on_a_row_without_overlap() {
        let layout = StrategyLayout::new(40, 100, 1200, 500);
        assert_eq!(layout.tabs.len(), StrategyTab::ALL.len());
        for (index, (_, rect)) in layout.tabs.iter().enumerate() {
            assert!(rect.min.x >= 40.0 && rect.max.x <= 1240.0);
            assert_eq!(rect.min.y, 100.0);
            if index > 0 {
                let previous = layout.tabs[index - 1].1;
                assert!(previous.max.x <= rect.min.x, "se pisan");
            }
        }
        assert!(layout.content.min.y >= 100.0 + StrategyLayout::TAB_HEIGHT as f32);
        assert!(layout.help.min.y >= layout.content.max.y);
        assert!(layout.help.max.y <= 600.0);
    }

    #[test]
    fn hit_test_resolves_tabs_content_and_help() {
        let layout = StrategyLayout::new(40, 100, 1200, 500);
        for tab in StrategyTab::ALL {
            let rect = layout.tab(tab).expect("pestaña");
            let center = rect.center();
            assert_eq!(
                layout.hit(center.x as i32, center.y as i32),
                Some(StrategyHit::Tab(tab))
            );
        }
        let content = layout.content.center();
        assert_eq!(
            layout.hit(content.x as i32, content.y as i32),
            Some(StrategyHit::Content)
        );
        let help = layout.help.center();
        assert_eq!(
            layout.hit(help.x as i32, help.y as i32),
            Some(StrategyHit::Help)
        );
        assert_eq!(layout.hit(0, 0), None);
    }

    #[test]
    fn a_tiny_area_still_lays_out() {
        let layout = StrategyLayout::new(0, 0, 1, 1);
        assert_eq!(layout.tabs.len(), StrategyTab::ALL.len());
        assert!(layout.content.max.y > layout.content.min.y);
        assert!(layout.help.max.y >= layout.help.min.y);
    }
}
