# rb-ui · pantallas, modos offline y editor

Lógica de interfaz de Rustball, sin renderer ni dependencias externas. El crate
solo depende de `rb-core`, `rb-data`, `rb-comp` y `rb-sim`.

## Arquitectura

```
AppState (screen.rs)
   │  mantiene World, pantalla actual, historial, selección y borradores
   ├─ menu_items()  → Vec<MenuItem>   (label + Action)
   ├─ activate()    → Outcome        (navega, ejecuta o abre un Prompt)
   ├─ submit_prompt(value)           (aplica el texto al campo pendiente)
   └─ view()        → ScreenView     (view.rs)
                         │
                         └─ frontend: consola (rb-app) o ventana (a futuro)
```

`ScreenView` es el contrato desacoplado: título, migas, líneas de detalle, menú
numerado, mensaje y prompt. Cualquier frontend puede dibujarlo como texto o como
widgets sin conocer la lógica del juego.

## Módulos

| módulo | responsabilidad |
|---|---|
| `screen` | máquina de estados, menús, acciones, comandos y prompts |
| `view` | construcción de la vista textual de cada pantalla |
| `editor` | operaciones de edición sobre `World` y catálogos de valores |
| `edit_fields` | campos editables de equipos, jugadores y competiciones |
| `competition_editor` | borrador de competición personalizada (`CustomCompetitionSpec`) |
| `competition_mode` | jugar una competición completa (liga, copa, grupos + llave) |
| `career` | carrera multi-temporada: `rb_comp::Season`, mercado, dirigencia y ascensos |
| `legend` | modo «Ser leyenda»: carrera de un jugador, progresión, mercado, selección y retiro |
| `lineup` | alineaciones: once titular, banco, capitán, auto-alineación y persistencia |
| `match_mode` | simulación de partidos con `rb-sim` y respaldo determinista |
| `picker` | búsqueda incremental y orden de los selectores de equipo/jugador |
| `training` | ejercicios de entrenamiento |
| `settings` | edición de `GameSettings` |
| `save` | guardado/carga de `World` en `saves/*.json` |
| `fields` | tipos de valor y parseo común de entradas |
| `text` | utilidades de texto (wrap, tablas, barras) |

## Modos y pantallas

Menú principal → amistoso, competiciones (liga/copa/custom), carrera, ser leyenda,
entrenamiento, editor (equipos, jugadores, competiciones y reglas), ajustes y
guardar/cargar. Cada pantalla tiene una `Screen` y declara acciones concretas; el
historial permite volver sin duplicar la lógica de cada flujo.

El editor ajusta las reglas **por competición**: sustituciones, banco, puntos,
alargue, penales, gol visitante, grupos, ida/vuelta y tercer puesto, además de
los datos de equipos, jugadores, transferencias y altas/bajas.

## Decisiones

- **Sin dependencias externas**: menú/interacción de consola con `std` (`rb-app`).
- **Partidos con `rb-sim`**: `match_mode::simulate_match` crea el motor y lo
  avanza hasta terminar. Mientras el motor no cierra el partido (placeholder),
  se usa un modelo rápido de Poisson basado en la fuerza de los planteles; el
  resultado indica `from_sim` para que la UI lo muestre.
- **Carrera multi-temporada**: usa `rb_comp::Season` como única fuente de verdad
  de fixtures, tablas, llaves y campeones (liga + copa + supercopa del mundo).
  Encima agrega mercado de pases con presupuesto, ventas, agentes libres y
  límite de plantel; objetivos de la dirigencia con reputación y premios; y el
  pasaje de temporada con ascensos/descensos aplicados a las competiciones del
  mundo. Los partidos se simulan con `rb_sim::quick_simulate` y las series
  eliminatorias empatadas se definen por penales deterministas.
- **Ser leyenda**: carrera de un jugador (nombre, posición, edad, dorsal,
  atributos y club inicial). La temporada del club se juega con `rb_comp::Season`
  y `rb_sim::quick_simulate`; la actuación individual sale de la fuerza del
  equipo, el overall, los minutos y un RNG con semilla. Al cerrar la temporada
  se aplican progresión por rendimiento y edad, convocatoria a la selección,
  ofertas de mercado y, desde los 30 años (obligatorio a los 38), el retiro. La
  leyenda no modifica el mundo: es estado de sesión guardable en
  `saves/legends/*.json`.
- **Búsqueda en selectores**: el mundo tiene cientos de equipos y jugadores, así
  que recorrer la lista con el cursor no escala. `picker.rs` define
  `PickerFilter` (consulta + criterio de orden). La comparación normaliza
  mayúsculas y acentos con una tabla propia (sin crates de Unicode) y exige que
  *todos* los términos aparezcan en el texto: se busca por nombre, sigla,
  ciudad, país y liga en equipos; nombre, posición, nacionalidad, club y liga en
  jugadores. El orden rota nombre → liga → país → overall (la «liga» de un
  equipo es la primera competición de liga que lo contiene). Los controles
  «Buscar» y «Orden» van primeros en el menú del selector porque filtrar es la
  acción principal. El prompt de búsqueda aplica el texto al enviarlo y un texto
  vacío **limpia** el filtro en vez de cancelar; los frontends que reenvíen cada
  tecla pueden usar `AppState::picker_push_char`/`picker_pop_char` para filtrado
  incremental en vivo. El cursor se reposiciona solo en el primer resultado.
- **Guardado**: JSON legible de `World` (`saves/<nombre>.json`), con nombres
  saneados. La carrera es estado de sesión; el mundo (equipos, dinero,
  competiciones) se puede guardar desde la pantalla Guardar/Cargar.
- **Alineación**: `Lineup` guarda el once en orden de puesto, el banco y el
  capitán. `LineupBook` persiste en `saves/lineups/book.json`. La alineación no vive
  en `rb-data` (es estado de sesión que cambia antes de cada partido) y el
  frontend de ventana la aplica sobre `MatchEngine` antes del primer paso.
  Auto-alineación por overall/posición, intercambio titular↔banco, capitán y
  reasignación al cambiar de formación.
- **Determinismo**: semillas que avanzan con cada partido; misma semilla ⇒ mismo
  resultado. La carrera no usa azar escondido: mismo mundo y semilla reproducen
  la misma temporada.

## Frontend de consola (`rb-app`)

`rustball editor` abre el editor interactivo; `rustball career` el modo carrera.
Comandos de los menús: `w`/`s` mover, `enter` elegir, número como atajo, `b`
volver, `h` inicio y `q` salir. En un prompt, el valor vacío cancela.

## Tests

`cargo test -p rb-ui -p rb-app` cubre navegación, edición de todos los campos,
borradores de competición, simulación de competiciones, carrera, ser leyenda
(temporada completa, progresión, mercado, retiro y determinismo), entrenamiento,
guardado/carga, búsqueda y orden de los selectores (mayúsculas/acentos, lista
vacía, selección del resultado filtrado, limpieza del filtro) y una sesión de
consola guionada.
