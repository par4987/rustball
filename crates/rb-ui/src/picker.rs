//! Búsqueda y orden de los selectores masivos de equipo/jugador.
//!
//! El mundo puede tener cientos de equipos y jugadores, así que recorrer la
//! lista con el cursor no alcanza. [`PickerFilter`] guarda la consulta de texto
//! y el criterio de orden; la pantalla del selector la aplica al construir el
//! menú. Los frontends pueden alimentarla tecla a tecla ([`PickerFilter::push`],
//! [`PickerFilter::pop`]) para un filtro incremental, o enviar la consulta
//! completa desde el prompt dedicado ([`PickerFilter::set_query`]).
//!
//! La comparación normaliza mayúsculas y acentos y exige que *todos* los
//! términos de la consulta aparezcan en el texto buscado: «sur bue» encuentra
//! «Atlético del Sur» por nombre y ciudad.

use rb_data::{CompetitionKind, TeamId, World};

/// Criterio de orden de la lista filtrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickerSort {
    /// Alfabético por nombre (por defecto).
    #[default]
    Name,
    /// Liga del equipo (o del club del jugador) y después nombre.
    League,
    /// País (del equipo o nacionalidad del jugador) y después nombre.
    Country,
    /// Overall descendente (fuerza del equipo o media del jugador).
    Overall,
}

impl PickerSort {
    /// Todos los criterios, en el orden en que rota el atajo.
    pub const ALL: [PickerSort; 4] = [
        PickerSort::Name,
        PickerSort::League,
        PickerSort::Country,
        PickerSort::Overall,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PickerSort::Name => "Nombre",
            PickerSort::League => "Liga",
            PickerSort::Country => "País",
            PickerSort::Overall => "Overall",
        }
    }

    /// Siguiente criterio del ciclo nombre → liga → país → overall.
    pub fn next(self) -> Self {
        match self {
            PickerSort::Name => PickerSort::League,
            PickerSort::League => PickerSort::Country,
            PickerSort::Country => PickerSort::Overall,
            PickerSort::Overall => PickerSort::Name,
        }
    }
}

/// Pasa un texto a minúsculas y le saca los acentos.
///
/// Es el corazón de la búsqueda: «Atlético», «atletico» y «ATLÉTICO» tienen que
/// encontrar lo mismo. También descarta las marcas diacríticas combinantes
/// (U+0300..U+036F) por si el dato viene descompuesto (e + acento agudo).
pub fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(|c| c.to_lowercase())
        .map(fold_accent)
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .collect()
}

/// Reduce una letra acentuada a su letra base (sin dependencias de Unicode).
fn fold_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' | 'æ' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ğ' => 'g',
        'í' | 'ì' | 'î' | 'ï' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ł' | 'ĺ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'œ' => 'o',
        'ŕ' | 'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' | 'ţ' => 't',
        'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ž' | 'ż' => 'z',
        other => other,
    }
}

/// ¿El texto buscado contiene todos los términos de la consulta?
///
/// Una consulta vacía (o solo espacios) acepta todo. La comparación ignora
/// mayúsculas y acentos en ambos lados.
pub fn matches(haystack: &str, query: &str) -> bool {
    let haystack = normalize(haystack);
    let query = normalize(query);
    let mut tokens = query.split_whitespace().peekable();
    if tokens.peek().is_none() {
        return true;
    }
    tokens.all(|token| haystack.contains(token))
}

/// Liga principal de un equipo: la primera competición de liga que lo contiene.
///
/// Si no juega ninguna liga se usa la primera competición que lo incluya (copa,
/// supercopa, etc.) para que el orden por liga no quede vacío; si no está
/// inscripto en nada, se devuelve un texto vacío.
pub fn team_league(world: &World, team: TeamId) -> String {
    let mut fallback = String::new();
    for competition in world.competitions.values() {
        if !competition.teams.contains(&team) {
            continue;
        }
        if competition.kind == CompetitionKind::League {
            return competition.name.clone();
        }
        if fallback.is_empty() {
            fallback = competition.name.clone();
        }
    }
    fallback
}

/// Filtro incremental + criterio de orden del selector.
///
/// Es estado puro (sin mundo): la pantalla decide sobre qué textos lo aplica.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PickerFilter {
    query: String,
    sort: PickerSort,
}

impl PickerFilter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Consulta actual tal como la escribió el usuario.
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn sort(&self) -> PickerSort {
        self.sort
    }

    /// ¿Hay una consulta que restrinja la lista?
    pub fn is_active(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// ¿El texto pasa el filtro actual?
    pub fn accepts(&self, haystack: &str) -> bool {
        matches(haystack, &self.query)
    }

    /// Agrega un carácter (filtro incremental desde un frontend).
    ///
    /// Devuelve `true` si la consulta cambió. Los caracteres de control
    /// (backspace, enter, etc.) se ignoran: esos se manejan con [`Self::pop`].
    pub fn push(&mut self, c: char) -> bool {
        if c.is_control() {
            return false;
        }
        self.query.push(c);
        true
    }

    /// Borra el último carácter. Devuelve `true` si había algo para borrar.
    pub fn pop(&mut self) -> bool {
        self.query.pop().is_some()
    }

    /// Reemplaza la consulta completa (prompt dedicado). Devuelve si cambió.
    pub fn set_query(&mut self, query: impl Into<String>) -> bool {
        let query = query.into();
        if self.query == query {
            return false;
        }
        self.query = query;
        true
    }

    /// Limpia la consulta. Devuelve si había algo que limpiar.
    pub fn clear(&mut self) -> bool {
        if self.query.is_empty() {
            false
        } else {
            self.query.clear();
            true
        }
    }

    /// Rota al siguiente criterio de orden y lo devuelve.
    pub fn cycle_sort(&mut self) -> PickerSort {
        self.sort = self.sort.next();
        self.sort
    }

    pub fn set_sort(&mut self, sort: PickerSort) {
        self.sort = sort;
    }

    /// Texto corto para la vista: filtro y orden activos.
    pub fn summary(&self) -> String {
        if self.is_active() {
            format!(
                "filtro «{}» · orden {}",
                self.query.trim(),
                self.sort.label()
            )
        } else {
            format!("sin filtro · orden {}", self.sort.label())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_ignores_case_and_accents() {
        assert_eq!(normalize("Atlético Córdoba"), "atletico cordoba");
        assert_eq!(normalize("UNIÓN PORTUARIA"), "union portuaria");
        assert_eq!(normalize("Müller"), "muller");
        assert_eq!(normalize("Racing de la Ría"), "racing de la ria");
        assert_eq!(normalize("Ñandú"), "nandu");
    }

    #[test]
    fn normalize_strips_combining_marks() {
        // «Julián» descompuesto: J u l i a n + acento combinante.
        let decomposed = "Julia\u{0301}n";
        assert_eq!(normalize(decomposed), "julian");
    }

    #[test]
    fn matches_is_case_and_accent_insensitive() {
        assert!(matches("Atlético del Sur", "atletico"));
        assert!(matches("Atlético del Sur", "ATLÉTICO"));
        assert!(matches("Córdoba", "cordoba"));
        assert!(matches("Córdoba", "COR"));
    }

    #[test]
    fn matches_requires_every_token() {
        assert!(matches("Atlético del Sur · Buenos Aires", "sur bue"));
        assert!(!matches("Atlético del Sur", "sur rosario"));
    }

    #[test]
    fn empty_query_accepts_everything() {
        assert!(matches("cualquier cosa", ""));
        assert!(matches("cualquier cosa", "   "));
    }

    #[test]
    fn filter_push_pop_clear() {
        let mut filter = PickerFilter::new();
        assert!(!filter.is_active());
        // Sin consulta todo pasa el filtro.
        assert!(filter.accepts("Atlético"));

        for c in "atle".chars() {
            assert!(filter.push(c));
        }
        assert!(filter.is_active());
        assert_eq!(filter.query(), "atle");
        assert!(filter.accepts("Atlético del Sur"));

        assert!(filter.pop());
        assert_eq!(filter.query(), "atl");
        assert!(filter.clear());
        assert!(!filter.clear());
        assert!(!filter.is_active());
    }

    #[test]
    fn filter_ignores_control_characters() {
        let mut filter = PickerFilter::new();
        assert!(!filter.push('\n'));
        assert!(!filter.push('\u{8}'));
        assert_eq!(filter.query(), "");
    }

    #[test]
    fn set_query_reports_changes() {
        let mut filter = PickerFilter::new();
        assert!(filter.set_query("madrid"));
        assert!(!filter.set_query("madrid"));
        assert_eq!(filter.query(), "madrid");
    }

    #[test]
    fn sort_cycles_through_all_criteria() {
        let mut filter = PickerFilter::new();
        assert_eq!(filter.sort(), PickerSort::Name);
        let mut seen = vec![filter.sort()];
        for _ in 0..PickerSort::ALL.len() - 1 {
            seen.push(filter.cycle_sort());
        }
        assert_eq!(seen, PickerSort::ALL.to_vec());
        assert_eq!(filter.cycle_sort(), PickerSort::Name);
    }

    #[test]
    fn summary_mentions_filter_and_sort() {
        let mut filter = PickerFilter::new();
        assert_eq!(filter.summary(), "sin filtro · orden Nombre");
        filter.set_query("sur");
        filter.cycle_sort();
        assert_eq!(filter.summary(), "filtro «sur» · orden Liga");
    }

    #[test]
    fn team_league_prefers_league_over_cup() {
        let world = World::sample();
        let team = *world.teams.keys().next().unwrap();
        assert_eq!(team_league(&world, team), "Liga Nacional de Ejemplo");
    }

    #[test]
    fn team_league_empty_for_team_without_competitions() {
        let mut world = World::sample();
        let id = world.create_team("Sin Liga FC");
        assert_eq!(team_league(&world, id), "");
    }
}
