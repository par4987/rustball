# Propuesta: competiciones de selecciones, convocatoria estilo PES y agentes libres

> **Documento histórico (18/12/2026).** Esta propuesta **ya se implementó** y se
> conserva como registro del diseño y de las decisiones. Estado actual en
> [STATUS.md](../STATUS.md); el mapa de juego en
> [MODOS_Y_PROGRESO.md](MODOS_Y_PROGRESO.md).
>
> Implementación por fases (commits del repo):
>
> | Fase | Commit |
> |---|---|
> | 0. Fundaciones (estado internacional opcional, convocatoria de 23, `match_squad`, validaciones) | `c51b539` |
> | 1. Competiciones (ciclo de 4 años, ventanas, calendario) | `7205f15` |
> | 2. Convocatoria y partidos de selección en carrera | `da2d057` |
> | 3. Eliminatorias con cupos por confederación | `90c45ef` |
> | 4. Agentes libres operados por la IA | `420f82d` |

**Estado original del documento:** propuesta de diseño e implementación. No hay código implementado todavía.


**Alcance:** las tres mejoras diagnosticadas en el estado actual:

1. Competiciones de selecciones (Mundial, continentales, amistosos, eliminatorias y calendario).
2. Convocatoria estilo PES (elegir y convocar jugadores de clubes, torneos y agentes libres para una selección).
3. Agentes libres integrados al mercado de la IA (hoy existen para el usuario y el editor, pero la IA no los ficha).

El diseño mantiene el juego offline, determinista y sin dependencias externas de runtime.

---

## 0. Criterios que ordenan el diseño

1. **`Player.team` sigue siendo el club** (o `None` si el jugador está libre). Una selección nunca se asigna como `Player.team`: la convocatoria es una relación aparte.
2. **`Season` sigue siendo la única fuente de verdad** de fixtures, tablas, llaves y campeones. `World` guarda inscripciones, ciclo internacional y convocatorias.
3. **Separar "dueño del jugador" de "plantel para el partido"**: `World::players_of` sigue significando "jugadores del club"; para armar un partido se agrega un resolver `World::match_squad(team)`.
4. **Compatibilidad de guardados**: todo dato nuevo va en un campo opcional con valor por defecto (como ya se hace con `physics` en `crates/rb-data/src/world.rs:648-652`), sin romper saves viejos.
5. **Determinismo**: `BTreeMap`, vectores ordenados por ID y seeds derivadas del seed existente; nada de `HashMap`.

---

## 1. Bloque A — Competiciones de selecciones

### A.1 Estado internacional en `World`

Hoy `build_international` (`crates/rb-data/src/international.rs:471`) solo se invoca desde `World::sample()` (`crates/rb-data/src/sample.rs:385`). Propuesta:

- Agregar a `World` un campo opcional `international: InternationalState`:

  ```rust
  pub struct InternationalState {
      pub config: InternationalConfig,
      pub squads: BTreeMap<TeamId, NationalSquad>,
      pub editions: BTreeMap<CompetitionId, InternationalEdition>,
  }
  ```

  Se serializa como `"international"` opcional en `world.rs:616-680`; si falta en un guardado viejo, arranca vacío.

- Crear `World::ensure_international(&mut self)`, idempotente, que llama a `build_international`. Se ejecuta en:
  - carga de mundo,
  - importación,
  - inicio de carrera y de leyenda,
  - apertura del modo competición.

- Agregar helpers `is_national_team(world, team)` y `national_country(world, team)`, basados en la detección por nombre contra el catálogo `COUNTRIES` de `international.rs`.
- `World::validate` debe chequear selecciones duplicadas, competiciones internacionales y convocatorias.
- `crates/rb-data/src/presets.rs` sigue excluyendo selecciones de los presets de clubes.

### A.2 Calendario y ciclos

Hoy el Mundial y los continentales se juegan **todas las temporadas**, porque `Season::from_world` (`crates/rb-comp/src/season.rs:281-296`) incluye toda competición que no sea `Friendly`.

- Definir el ciclo en `InternationalState`:
  - Mundial: `season % 4 == 2`.
  - Continentales: `season % 4 == 0`.
  - Eliminatorias al Mundial: `season % 4 == 1`.
  - Eliminatorias continentales: `season % 4 == 3`.
  - Amistosos: siguen fuera de la temporada automática.
- `Season::from_world(world, year, config)` consulta `world.international.active(comp_id, year)` para incluir solo las competiciones que corresponden a ese año.
- **Ventanas internacionales**: reservar fechas sin partidos de clubes (o, como mínimo, sin clubes de los convocados) en `Season`, para que un convocado no juegue dos partidos el mismo día.
- Validar esa regla en `Season` con un test explícito de colisiones por jugador.

### A.3 Formato y eliminatorias

- **Regla adaptativa**:
  - Si la cantidad de selecciones es menor o igual a los cupos del torneo, juegan todas (comportamiento actual: Mundial de 8, continentales con todas las selecciones de la confederación si llegan a 4).
  - Si hay más selecciones que cupos, se crea una competición real de **Eliminatorias [Confederación]** (liga o grupos) y las mejores posiciones clasifican a la fase final.
- `InternationalConfig` define `world_cup_slots` y cupos por confederación con valores por defecto deterministas; a futuro se pueden exponer en el editor.
- Para la clasificación entre temporadas:
  - Extender `SeasonReport` (`season.rs:255-261`) con `qualified: BTreeMap<CompetitionId, Vec<TeamId>>`.
  - En `Career::next_season` (`crates/rb-ui/src/career.rs:1215-1500`), antes de crear la nueva `Season`, aplicar la clasificación internacional con una función `apply_international_changes(world, &report)` análoga a `apply_division_changes`.
- **Primera entrega**: ciclo de 4 años + Mundial/continentales con todos los participantes + ventanas. Las eliminatorias entran cuando el mundo tenga selecciones de sobra; no crear eliminatorias vacías con 8 selecciones.

### A.4 Validación y editor

- `World::validate` debe verificar que las competiciones internacionales tengan equipos válidos y sin duplicados.
- El editor debe distinguir selecciones de clubes: no ofrecer acciones de club sobre selecciones.
- Las selecciones siguen siendo elegibles para amistosos y competiciones desde el selector, agrupadas como "Selecciones Nacionales".

---

## 2. Bloque B — Convocatoria estilo PES

### B.1 Modelo de convocatoria

```rust
pub struct NationalSquad {
    pub players: Vec<PlayerId>,
    pub captain: Option<PlayerId>,
    pub updated_season: i32,
    pub confirmed: bool,
}
```

- **Tamaño objetivo: 23** (11 titulares + 12 de banco, coherente con `international_rules`); mínimo 16–18 para mundos chicos.
- La convocatoria vive en `world.international.squads: BTreeMap<TeamId, NationalSquad>`.
- **Elegibilidad** (`player_eligible(world, selection, player)`):
  - `player.nationality` normalizada contra el catálogo de países (`country_of_name`).
  - El jugador existe; no se exige club, así que **un agente libre también puede ser convocado**.
  - Los jugadores "legacy" que hoy pertenecen a la propia selección (`sample.rs`, selecciones con plantel propio) se aceptan como pool inicial de transición. Recomendación: migrar esos planteles a clubes o libres en una etapa posterior para que las selecciones dejen de ser dueñas de jugadores.
- Operaciones `call_up`, `remove_callup`, `auto_callup`: validan nacionalidad, duplicados y tope; **no tocan `Player.team`, `Team.squad` ni el mercado**.
- **Prohibir selecciones como destino de fichaje o venta**: `World::transfer_player` y el editor deben rechazar `Some(seleccion)`. Hoy el editor de plantel ofrece "Fichar agente libre" para cualquier equipo (`crates/rb-ui/src/screen.rs:1889-1892`), lo que permitiría fichar un libre a una selección.

### B.2 Resolver el plantel del partido sin romper el motor

Hoy `quick::team_strength` (`crates/rb-sim/src/quick.rs:33`), `build_match_team` (`crates/rb-sim/src/player.rs:524`) y `lineup.rs` usan `world.players_of(team)`, que filtra `player.team == Some(team)`. Un convocado pertenece a su club, así que no aparecería en la selección.

Solución:

- Mantener `World::players_of` como "pertenece al club".
- Agregar `World::match_squad(team) -> Vec<PlayerId>`:
  - Si `team` es selección y tiene convocatoria válida, devuelve los convocados.
  - Si no, devuelve `players_of(team)` (comportamiento actual para clubes).
- Cambiar `quick::team_strength`, `rb-sim::player::build_match_team` y `rb-ui::lineup::{squad_players, Lineup::auto}` para usar `match_squad`. `MatchEngine::new` y el resto del motor detallado heredan el cambio.
- `LineupBook` ya está indexado por `TeamId` (`crates/rb-ui/src/lineup.rs`): sirve para guardar la alineación de la selección. Al cambiar la convocatoria, podar titulares y banco que ya no estén convocados y recalcular con `auto`.
- Al borrar un jugador o retirarse, limpiar todas las convocatorias (`remove_player` → `prune_national_squads`).

### B.3 Flujo de usuario

- En `TeamSquad` del editor: si el equipo es selección, mostrar **Convocatoria** (lista de convocados, "Convocar jugador…", "Quitar de la convocatoria", "Auto-convocar") en lugar de las acciones de club.
- Reutilizar `Screen::PlayerPicker` con un nuevo `PickTarget::CallUpNational(TeamId)`; el filtro del selector usa `player_eligible` y excluye ya convocados. Mostrar club, competición, puesto, overall y nacionalidad; permitir buscar y filtrar.
- En carrera, nueva pantalla `Screen::CareerNational` accesible desde `CareerWeek` cuando `career.national_team` es `Some`:
  - Próximo partido y torneo.
  - Convocados agrupados por línea.
  - Pool de elegibles de todos los clubes, copas y agentes libres.
  - Botones "Convocar", "Quitar", "Auto-convocar", "Alinear" (reutiliza el editor de alineación) y "Confirmar convocatoria".
  - Comandos nuevos: `CallUpNational`, `RemoveCallUp`, `AutoCallUp`, `ConfirmNationalSquad`.
- Al aceptar `accept_national_offer` (`career.rs:1089-1111`), generar automáticamente la primera convocatoria.
- Para selecciones controladas por la IA: `ensure_ai_callups(world)` determinista al inicio de temporada o antes de cada torneo (23 mejores elegibles por puesto y overall, con desempate por ID); no recalcular en cada fecha.
- Las convocatorias quedan dentro de `World`, y `CareerSave` ya empaqueta `world + career` (`screen.rs:2877-2881`), así que se guardan con la carrera sin formato nuevo de save.

### B.4 Partidos de selección en carrera

- Generalizar `Career::play_next_round_inner` (`career.rs:650-784`) para considerar como equipos del usuario `[self.team, self.national_team]`:
  - En fechas de ventana internacional, el partido de la selección usa la convocatoria y la alineación guardada en `LineupBook`.
  - `play_career_round` (`crates/rb-app/src/window_ui.rs:859`) debe lanzar la ventana de partido para la selección cuando corresponde, reutilizando `pre_match_engine` (`window_ui.rs:9687-9709`).
  - Extender el mecanismo de resultado inyectado actual `(CompetitionId, usize, MatchResult)` a `(TeamId, CompetitionId, usize, MatchResult)` o a una lista, para poder inyectar el partido de selección.
- Registrar historial y títulos de selección por separado de los del club (partidos, victorias, empates, derrotas, torneos ganados) y mostrarlos en `CareerWeek`/historial. Ajustar reputación y ofertas si gana un torneo internacional.
- **Leyenda** (fase posterior): reemplazar `update_national` (`crates/rb-ui/src/legend.rs:1935-1970`), que hoy sortea 2–6 partidos y etiqueta según `season % 4`, por convocatorias y fixtures reales, o al menos alinear etiqueta y caps con la competición real en la que participa el jugador.

---

## 3. Bloque C — Agentes libres

Hoy existen y el usuario/editor puede operarlos, pero la IA no los ficha (`crates/rb-ui/src/transfers.rs:865-947` solo mueve jugadores entre clubes) y solo aparecen libres por acciones del usuario, ventas sin comprador o contratos vencidos propios.

### C.1 Mercado de agentes libres para la IA

- Nueva rutina determinista `ai_free_agent_round(world, excluded_team, seed)` llamada en `Career::next_season` (`career.rs:1352-1357`), después del ciclo de vida y antes o después de `ai_transfer_round`:
  - Clubes con plantel por debajo de un objetivo (p. ej. 20–23 jugadores) o con necesidad por posición.
  - Eligen agentes libres por overall, edad y posición; pagan `signing_cost` (25 % del valor) con su `budget`, igual que el mercado del usuario.
  - Excluir siempre el club del usuario; máximo de fichajes por club y por temporada; sin dejar clubes sin arquero ni bajo el mínimo.
  - Noticias del mercado: "X (libre) firmó con Y".
- **Liberaciones de la IA** al cierre de temporada (`ai_release_surplus`): clubes con excedente de plantel o veteranos de bajo nivel dejan libres jugadores con `transfer_player(player, None)`. Esto genera un pool real sin inventar jugadores.
- Validar que `transfer_player` con destino `None` no rompa convocatorias: el jugador sigue siendo elegible por nacionalidad; solo cambia su club.

### C.2 Reglas y UX

- Los agentes libres son elegibles para convocatorias como cualquier jugador de esa nacionalidad.
- No permitir "fichar un agente libre a una selección" desde el editor: las selecciones solo usan convocatoria.
- Mantener la ventana de pases para fichar libres en v1 (se puede evaluar después permitir libres fuera de ventana).
- Reutilizar `Career::free_agents` y `market_entries`; opcionalmente agregar filtro "solo libres" en el mercado.

---

## 4. Orden de implementación

| Fase | Contenido | Depende de | Esfuerzo |
|---|---|---|---|
| **0. Fundaciones** | `World.international` opcional, `is_national_team`, `match_squad`, cambios en `rb-sim`/`lineup`, prohibir selecciones como destino, tests de compatibilidad de saves | — | S |
| **1. Competiciones** | `ensure_international` en todos los puntos de entrada, ciclos de 4 años, ventanas internacionales, validaciones, UI/editor que distinguen selecciones | Fase 0 | M |
| **2. Convocatoria** | `NationalSquad`, elegibilidad, auto-callup, pantalla `CareerNational` + editor, convocatoria IA, partidos de selección en carrera | Fases 0 y 1 (ventanas) | L |
| **3. Eliminatorias** | `InternationalConfig` con cupos, competiciones de eliminatorias, `SeasonReport.qualified`, `apply_international_changes` en `next_season` | Fases 1 y 2 | M/L |
| **4. Libres IA** | `ai_free_agent_round`, `ai_release_surplus`, noticias | — (paralelizable con 1–3) | S/M |

---

## 5. Criterios de aceptación y pruebas

- **Guardados**: un `World` viejo sin campo `international` carga y se guarda; roundtrip de `World` y `CareerSave` conserva convocatorias y estado internacional.
- **Competiciones**: `ensure_international` es idempotente; un mundo importado con selecciones recibe Mundial/continentales; el Mundial solo aparece en años `% 4 == 2`; ninguna selección juega dos partidos el mismo día y ningún convocado coincide con partido de su club.
- **Convocatoria**:
  - rechaza nacionalidad no elegible, duplicados y exceso de 23;
  - `player.team` no cambia al convocar;
  - `quick_simulate` y `build_match_team` usan a los convocados;
  - al quitar un convocado, su alineación se poda;
  - la IA arma convocatorias válidas sin sobrescribir la del usuario.
- **Carrera**: aceptar oferta de selección → auto-convocatoria → jugar fecha internacional → resultado y títulos registrados; el club del usuario no se ve afectado.
- **Libres**: la IA ficha libres respetando presupuesto y necesidad, de forma determinista; no hay transferencias a selecciones; siguen pasando los tests actuales de mercado (`free_agents_are_marked_and_cheaper`, `career_market_signs_player`, etc.).

---

## 6. Riesgos y decisiones abiertas

- **Riesgo principal: doble partido de un convocado.** Un jugador convocado sigue en el plantel de su club. Mitigación: ventanas internacionales sin partidos de clubes y validación en `Season`/test.
- **Planteles legacy de selecciones.** El mundo de ejemplo ya tiene 18 jugadores por selección (`sample.rs:772`). Se aceptan como pool inicial; migrarlos requiere actualizar el mundo de ejemplo y sus tests.
- **Cupos del Mundial por confederación.** En v1 se pueden usar defaults deterministas; exponerlos en el editor queda para después.
- **Partido de selección jugable.** Recomendación: incluirlo en la Fase 2 reutilizando el pipeline de partido; si se quiere reducir riesgo, primero simularlo y dejar lo jugable para 2B.
- **Agentes libres fuera de ventana.** Recomendación: mantener la restricción de ventana en v1 y evaluar después.
