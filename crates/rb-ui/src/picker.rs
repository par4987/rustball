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
//!
//! Para elegir entre cientos de equipos la lista se agrupa por país y división
//! con [`team_groups`], dejando las selecciones nacionales en su propio grupo.

use std::collections::BTreeMap;

use rb_data::{Competition, CompetitionKind, TeamId, World};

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

/// Liga/división principal de un equipo: la liga de menor nivel que lo contiene.
///
/// Ante empate de nivel gana la liga del país del equipo (si existe) y después
/// la que se llama primero alfabéticamente, para que el resultado no dependa
/// del orden de inserción de las competiciones.
pub fn team_division<'a>(world: &'a World, team: TeamId) -> Option<&'a Competition> {
    let country = world.team(team).map(|t| t.country.trim()).unwrap_or("");
    world
        .competitions
        .values()
        .filter(|competition| {
            competition.kind == CompetitionKind::League && competition.teams.contains(&team)
        })
        .min_by_key(|competition| {
            (
                competition.country != country,
                competition.level,
                normalize(&competition.name),
            )
        })
}

/// Liga principal de un equipo: la primera competición de liga que lo contiene.
///
/// Si no juega ninguna liga se usa la primera competición que lo incluya (copa,
/// supercopa, etc.) para que el orden por liga no quede vacío; si no está
/// inscripto en nada, se devuelve un texto vacío.
pub fn team_league(world: &World, team: TeamId) -> String {
    if let Some(division) = team_division(world, team) {
        return division.name.clone();
    }
    world
        .competitions
        .values()
        .find(|competition| competition.teams.contains(&team))
        .map(|competition| competition.name.clone())
        .unwrap_or_default()
}

/// Grupo de equipos del selector: un país con una división, o las selecciones.
///
/// Los grupos son la unidad de navegación de la lista: cada uno lleva su
/// encabezado ([`TeamGroup::heading`]) y los equipos que lo integran en el
/// orden en que los recibió [`team_groups`] (el orden que fijó el filtro).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamGroup {
    /// País del grupo (vacío en el grupo de selecciones).
    pub country: String,
    /// Liga/división del grupo (vacía si el club no juega ninguna).
    pub division: String,
    /// Nivel de la división: 0 en selecciones y `u8::MAX` sin liga.
    pub level: u8,
    /// ¿Es el grupo de selecciones nacionales?
    pub national: bool,
    /// Equipos del grupo.
    pub teams: Vec<TeamId>,
}

impl TeamGroup {
    /// Encabezado del grupo para el menú, con la cantidad de equipos.
    ///
    /// El texto es ASCII salvo los acentos del país a propósito: el renderer de
    /// la ventana solo tiene glifos ASCII imprimibles y descarta el resto.
    pub fn heading(&self) -> String {
        if self.national {
            format!("SELECCIONES NACIONALES ({})", self.teams.len())
        } else if self.division.is_empty() {
            format!(
                "{} | Sin liga ({})",
                self.country.to_uppercase(),
                self.teams.len()
            )
        } else {
            format!(
                "{} | {} ({})",
                self.country.to_uppercase(),
                self.division,
                self.teams.len()
            )
        }
    }
}

/// Agrupa los equipos por país y división, con las selecciones en su propio
/// grupo al final.
///
/// El orden de los grupos es estable e independiente del orden recibido:
/// clubes por país (alfabético sin acentos), nivel de división y nombre de
/// liga; después las selecciones nacionales. Dentro de cada grupo se respeta
/// el orden de `teams`, que es el que produce el filtro/orden del selector.
/// Los ids repetidos o inexistentes no duplican equipos: se ignoran.
pub fn team_groups(world: &World, teams: &[TeamId]) -> Vec<TeamGroup> {
    // Clave de orden: (selecciones?, país, nivel, división) normalizada.
    let mut groups: BTreeMap<(u8, String, u8, String), TeamGroup> = BTreeMap::new();
    let mut seen: Vec<TeamId> = Vec::new();
    for id in teams {
        if seen.contains(id) {
            continue;
        }
        let Some(team) = world.team(*id) else {
            continue;
        };
        seen.push(*id);
        let (key, group) = if rb_data::international::country_of_name(&team.name).is_some() {
            (
                (1, String::new(), 0, String::new()),
                TeamGroup {
                    country: String::new(),
                    division: String::new(),
                    level: 0,
                    national: true,
                    teams: Vec::new(),
                },
            )
        } else {
            let country = match team.country.trim() {
                "" => "Sin país".to_string(),
                name => name.to_string(),
            };
            let (division, level) = match team_division(world, *id) {
                Some(competition) => (competition.name.clone(), competition.level),
                None => (String::new(), u8::MAX),
            };
            (
                (0, normalize(&country), level, normalize(&division)),
                TeamGroup {
                    country,
                    division,
                    level,
                    national: false,
                    teams: Vec::new(),
                },
            )
        };
        groups.entry(key).or_insert(group).teams.push(*id);
    }
    groups.into_values().collect()
}

/// Nivel del selector jerárquico de equipos.
///
/// El flujo estilo PES es país -> división -> equipo; la búsqueda de texto
/// salta la jerarquía y muestra la lista plana agrupada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickerStage {
    /// Eligiendo país (o «Selecciones nacionales»).
    #[default]
    Country,
    /// Eligiendo división/liga dentro del país.
    Division,
    /// Eligiendo equipo dentro de la división.
    Team,
}

impl PickerStage {
    /// Posición del nivel en la jerarquía (0 país, 1 división, 2 equipo).
    pub fn depth(self) -> usize {
        match self {
            PickerStage::Country => 0,
            PickerStage::Division => 1,
            PickerStage::Team => 2,
        }
    }
}

/// Rama elegida del selector: un país de clubes o las selecciones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerScope {
    /// Clubes de un país.
    Country(String),
    /// Selecciones nacionales, como categoría propia.
    National,
}

impl PickerScope {
    /// Nombre legible de la rama.
    pub fn label(&self) -> String {
        match self {
            PickerScope::Country(country) => country.clone(),
            PickerScope::National => "Selecciones nacionales".into(),
        }
    }
}

/// Estado de navegación del selector jerárquico país -> división -> equipo.
///
/// Lo guarda la pantalla entre cuadros: [`TeamPickerPath::up`] es la vuelta
/// atrás de un nivel y se usa antes de abandonar el selector.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TeamPickerPath {
    pub stage: PickerStage,
    pub scope: Option<PickerScope>,
    pub division: Option<String>,
}

impl TeamPickerPath {
    pub fn new() -> Self {
        Self::default()
    }

    /// Vuelve al primer nivel (al abrir el selector o al elegir un equipo).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Entra a un país o a las selecciones: ahora se eligen divisiones.
    pub fn enter_scope(&mut self, scope: PickerScope) {
        self.scope = Some(scope);
        self.division = None;
        self.stage = PickerStage::Division;
    }

    /// Entra a una división: ahora se eligen equipos.
    pub fn enter_division(&mut self, division: impl Into<String>) {
        self.division = Some(division.into());
        self.stage = PickerStage::Team;
    }

    /// Sube un nivel. Devuelve `true` si sigue dentro del selector y `false`
    /// si ya estaba en el primer nivel (hay que salir de la pantalla).
    pub fn up(&mut self) -> bool {
        match self.stage {
            PickerStage::Team => {
                self.stage = PickerStage::Division;
                self.division = None;
                true
            }
            PickerStage::Division => {
                self.stage = PickerStage::Country;
                self.scope = None;
                true
            }
            PickerStage::Country => false,
        }
    }

    /// Migas de pan de la rama actual ("Argentina › Primera División").
    pub fn breadcrumb(&self) -> String {
        let mut parts = Vec::new();
        if let Some(scope) = &self.scope {
            parts.push(scope.label());
        }
        if let Some(division) = &self.division {
            parts.push(if division.is_empty() {
                "Sin división".to_string()
            } else {
                division.clone()
            });
        }
        parts.join(" › ")
    }
}

/// Entrada del nivel país del selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountryEntry {
    pub scope: PickerScope,
    pub teams: usize,
    pub divisions: usize,
}

impl CountryEntry {
    /// Texto del ítem: país con cantidad de divisiones y equipos.
    pub fn label(&self) -> String {
        match &self.scope {
            PickerScope::National => format!("SELECCIONES NACIONALES ({})", self.teams),
            PickerScope::Country(country) => {
                if self.divisions > 1 {
                    format!(
                        "{} · {} divisiones ({})",
                        country.to_uppercase(),
                        self.divisions,
                        self.teams
                    )
                } else {
                    format!("{} ({})", country.to_uppercase(), self.teams)
                }
            }
        }
    }
}

/// Entrada del nivel división del selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DivisionEntry {
    /// Nombre de la liga; vacío si el equipo no juega ninguna.
    pub name: String,
    /// Nivel de la división (0 en selecciones, `u8::MAX` sin liga).
    pub level: u8,
    pub teams: usize,
}

impl DivisionEntry {
    /// Texto del ítem: liga, nivel y cantidad de equipos.
    pub fn label(&self) -> String {
        match (self.name.is_empty(), self.level) {
            (true, _) => format!("Sin división ({})", self.teams),
            (false, level) if level != u8::MAX => {
                format!("{} · Nivel {} ({})", self.name, level, self.teams)
            }
            (false, _) => format!("{} ({})", self.name, self.teams),
        }
    }
}

/// Países con equipos en la lista y el grupo de selecciones, en el orden de
/// [`team_groups`] (país alfabético y selecciones al final).
pub fn country_entries(world: &World, teams: &[TeamId]) -> Vec<CountryEntry> {
    let mut entries: Vec<CountryEntry> = Vec::new();
    for group in team_groups(world, teams) {
        let scope = if group.national {
            PickerScope::National
        } else {
            PickerScope::Country(group.country.clone())
        };
        match entries.iter_mut().find(|entry| entry.scope == scope) {
            Some(entry) => {
                entry.teams += group.teams.len();
                entry.divisions += 1;
            }
            None => entries.push(CountryEntry {
                scope,
                teams: group.teams.len(),
                divisions: 1,
            }),
        }
    }
    entries
}

/// Divisiones de la rama elegida (una sola entrada ficticia si son selecciones).
pub fn division_entries(
    world: &World,
    teams: &[TeamId],
    scope: &PickerScope,
) -> Vec<DivisionEntry> {
    let mut entries = Vec::new();
    for group in team_groups(world, teams) {
        let belongs = match scope {
            PickerScope::National => group.national,
            PickerScope::Country(country) => !group.national && &group.country == country,
        };
        if belongs {
            entries.push(DivisionEntry {
                name: group.division,
                level: group.level,
                teams: group.teams.len(),
            });
        }
    }
    entries
}

/// Equipos de la división elegida dentro de la rama actual.
pub fn scope_teams(
    world: &World,
    teams: &[TeamId],
    scope: &PickerScope,
    division: &str,
) -> Vec<TeamId> {
    let mut out = Vec::new();
    for group in team_groups(world, teams) {
        let belongs = match scope {
            PickerScope::National => group.national,
            PickerScope::Country(country) => !group.national && &group.country == country,
        };
        if belongs && group.division == division {
            out.extend(group.teams);
        }
    }
    out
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

    #[test]
    fn team_division_prefers_lowest_level_league() {
        let mut world = World::empty();
        let team = world.create_team("Test FC");
        world.team_mut(team).unwrap().country = "Argentina".into();

        let mut segunda = Competition::empty(world.alloc_competition_id());
        segunda.name = "Segunda".into();
        segunda.kind = CompetitionKind::League;
        segunda.level = 4;
        segunda.teams = vec![team];
        world.add_competition(segunda);

        let mut primera = Competition::empty(world.alloc_competition_id());
        primera.name = "Primera".into();
        primera.kind = CompetitionKind::League;
        primera.level = 3;
        primera.teams = vec![team];
        world.add_competition(primera);

        assert_eq!(team_division(&world, team).unwrap().name, "Primera");
        assert_eq!(team_league(&world, team), "Primera");
    }

    #[test]
    fn groups_cover_every_team_once() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let groups = team_groups(&world, &ids);

        let mut flattened: Vec<TeamId> =
            groups.iter().flat_map(|g| g.teams.iter().copied()).collect();
        flattened.sort();
        let mut expected = ids.clone();
        expected.sort();
        assert_eq!(flattened, expected, "cada equipo aparece una sola vez");

        // Los ids repetidos o inexistentes no duplican entradas.
        let with_noise: Vec<TeamId> = ids
            .iter()
            .copied()
            .chain(ids.iter().copied())
            .chain([TeamId(999_999)])
            .collect();
        let noisy = team_groups(&world, &with_noise);
        assert_eq!(noisy, groups);
    }

    #[test]
    fn selections_have_their_own_group_at_the_end() {
        let world = World::sample();
        let selections: Vec<TeamId> = rb_data::international::national_teams(&world)
            .iter()
            .map(|national| national.team)
            .collect();
        assert!(selections.len() >= 2, "el mundo de ejemplo trae selecciones");

        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let groups = team_groups(&world, &ids);
        assert_eq!(
            groups.iter().filter(|group| group.national).count(),
            1,
            "un solo grupo de selecciones"
        );
        let national = groups.last().unwrap();
        assert!(national.national, "las selecciones van al final");
        let mut in_group = national.teams.clone();
        in_group.sort();
        let mut expected = selections.clone();
        expected.sort();
        assert_eq!(in_group, expected);
        assert_eq!(
            national.heading(),
            format!("SELECCIONES NACIONALES ({})", selections.len())
        );
        assert!(groups
            .iter()
            .take(groups.len() - 1)
            .all(|group| !group.national));
    }

    #[test]
    fn groups_are_ordered_by_country_and_division() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let groups = team_groups(&world, &ids);
        let clubs: Vec<&TeamGroup> = groups.iter().filter(|group| !group.national).collect();

        let keys: Vec<(String, u8, String)> = clubs
            .iter()
            .map(|group| {
                (
                    normalize(&group.country),
                    group.level,
                    normalize(&group.division),
                )
            })
            .collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "clubes ordenados por país, nivel y liga");

        // Cada grupo es homogéneo: todos sus equipos comparten división.
        for group in &clubs {
            for team in &group.teams {
                let division = team_division(&world, *team);
                assert_eq!(
                    division.map(|c| c.name.as_str()).unwrap_or(""),
                    group.division.as_str()
                );
                assert_eq!(division.map(|c| c.level).unwrap_or(u8::MAX), group.level);
                assert_eq!(world.team(*team).unwrap().country.trim(), group.country);
            }
        }

        // Estable: el orden de los grupos no depende del orden de entrada.
        let mut reversed = ids.clone();
        reversed.reverse();
        let reversed_groups = team_groups(&world, &reversed);
        let headings: Vec<String> = groups.iter().map(TeamGroup::heading).collect();
        let reversed_headings: Vec<String> =
            reversed_groups.iter().map(TeamGroup::heading).collect();
        assert_eq!(headings, reversed_headings);
    }

    #[test]
    fn group_heading_for_team_without_league() {
        let mut world = World::empty();
        let team = world.create_team("Suelto FC");
        let groups = team_groups(&world, &[team]);
        assert_eq!(groups.len(), 1);
        assert!(!groups[0].national);
        assert_eq!(groups[0].division, "");
        assert_eq!(groups[0].heading(), "SIN PAÍS | Sin liga (1)");
    }

    #[test]
    fn picker_path_navigates_deep_and_back() {
        let mut path = TeamPickerPath::new();
        assert_eq!(path.stage, PickerStage::Country);
        assert_eq!(path.breadcrumb(), "");

        path.enter_scope(PickerScope::Country("Argentina".into()));
        assert_eq!(path.stage, PickerStage::Division);
        assert_eq!(path.breadcrumb(), "Argentina");

        path.enter_division("Primera");
        assert_eq!(path.stage, PickerStage::Team);
        assert_eq!(path.breadcrumb(), "Argentina › Primera");

        assert!(path.up(), "de equipo a división");
        assert_eq!(path.stage, PickerStage::Division);
        assert_eq!(path.division, None);
        assert!(path.up(), "de división a país");
        assert_eq!(path.stage, PickerStage::Country);
        assert_eq!(path.scope, None);
        assert!(!path.up(), "en el primer nivel ya hay que salir del selector");
    }

    #[test]
    fn picker_path_national_branch_and_reset() {
        let mut path = TeamPickerPath::new();
        path.enter_scope(PickerScope::National);
        path.enter_division("");
        assert_eq!(path.breadcrumb(), "Selecciones nacionales › Sin división");
        path.reset();
        assert_eq!(path, TeamPickerPath::new());
    }

    #[test]
    fn country_entries_cover_every_team_and_group_selections() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let entries = country_entries(&world, &ids);
        let total: usize = entries.iter().map(|entry| entry.teams).sum();
        assert_eq!(total, ids.len(), "cada equipo cae en una sola entrada");

        let national = entries
            .iter()
            .find(|entry| entry.scope == PickerScope::National)
            .expect("el mundo de ejemplo trae selecciones");
        assert_eq!(
            entries.last().unwrap().scope,
            PickerScope::National,
            "las selecciones van al final"
        );
        assert_eq!(
            national.teams,
            rb_data::international::national_teams(&world).len()
        );
        assert!(national.label().starts_with("SELECCIONES NACIONALES"));

        // Los países quedan ordenados alfabéticamente (sin acentos).
        let countries: Vec<String> = entries
            .iter()
            .filter_map(|entry| match &entry.scope {
                PickerScope::Country(country) => Some(normalize(country)),
                PickerScope::National => None,
            })
            .collect();
        let mut sorted = countries.clone();
        sorted.sort();
        assert_eq!(countries, sorted);
    }

    #[test]
    fn divisions_and_teams_partition_a_country() {
        let world = World::sample();
        let ids: Vec<TeamId> = world.teams.keys().copied().collect();
        let country = country_entries(&world, &ids)
            .into_iter()
            .find(|entry| matches!(entry.scope, PickerScope::Country(_)) && entry.teams > 2)
            .map(|entry| entry.scope)
            .expect("hay un país con equipos");

        let divisions = division_entries(&world, &ids, &country);
        assert!(!divisions.is_empty());
        let expected: usize = country_entries(&world, &ids)
            .iter()
            .find(|entry| entry.scope == country)
            .unwrap()
            .teams;
        let mut teams: Vec<TeamId> = divisions
            .iter()
            .flat_map(|division| scope_teams(&world, &ids, &country, &division.name))
            .collect();
        teams.sort();
        teams.dedup();
        assert_eq!(teams.len(), expected, "las divisiones cubren el país entero");
        assert!(divisions
            .iter()
            .all(|division| !division.label().is_empty()));
    }
}
