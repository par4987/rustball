# Investigación de menús de PES 2017 (sólo estructura, sin assets)

Documento de investigación para acercar los menús de Rustball a la experiencia
de PES/FIFA. **Regla legal aplicada**: no se copiaron assets, imágenes, sonidos,
tipografías ni textos de Konami. Sólo se leyó la estructura (nombres de flujos,
jerarquía, campos de datos y conceptos de pantalla) para inspirar un diseño
propio, dibujado íntegramente por el proyecto.

## 1. Metodología y fuentes

La instalación de PES 2017 del entorno (`E:\Projects\PES\PES 2017`) contiene
CPKs desempaquetados, tablas pesdb decodificadas, scripts de flujo y las
traducciones `.str`. Lo que se pudo leer:

| Fuente | Qué aporta | Estado |
|---|---|---|
| `flow_dt16/common/script/flow/**/*.json` | Grafo de pantallas: cada menú declara `events` con `to` (destino), `data.type` (`menu`/`process`/`command`), `bgId`, claves de título | Texto plano parcial: el comienzo del JSON es legible y el resto está empaquetado/cifrado |
| `cpk/dt90/test/flow/**/*.json` | Menú de depuración y unitario del motor: muestra las categorías de primer nivel en `MenuUnit.json` | Legible |
| `strings/spa_all.str.dec` (+ `eng`, `ger`) | Tabla de localización decodificada: 202 categorías (`count = 0xCA`) con cadenas de menú, ayuda y nombres de conceptos | Legible |
| `cpk/pesdb/*.dec` | Tablas de datos que alimentan los menús: `TacticsFormation2.dec`, `Tactics2.dec`, `PlayerAssignment2.dec`, `Competition*.dec`, `Team.dec` | Legible |
| `flow_dt00/common/menu/**` | Sistema de menús: `system/cmnPartsComposite.bin`, `system/cmnTexture.bin`, `font/pes_fnt.bin` | Empaquetado (WESYS); no legible con las herramientas del entorno |
| `PES2017-ANALISIS-COMPLETO.md`, `PES2017-VIABILIDAD-COMPETENCIAS.md`, `MATCH_RULES_FINDINGS.md` | Investigaciones previas del propio entorno sobre el motor y la capa de menús | Legible |
| `read_menu_json.py` | Script previo para extraer JSON de menú de `dt90_win.cpk` | Se ejecutó: no encontró JSON de menú en ese CPK |

## 2. Arquitectura de menús observada

Evidencia: `PES2017-ANALISIS-COMPLETO.md` (motor "cobra"/`lib::kps`, namespaces
`menu` y `process`, TinyXML, `.xtls` con nombres de menú) y
`PES2017-VIABILIDAD-COMPETENCIAS.md` §4 ("la capa de menús también es
data-driven").

- **Menús data-driven**: la UI no está cableada en el EXE. Cada pantalla es un
  "flow" descrito por JSON (`flow_dt16/...`) más archivos `.bin` de piezas de
  menú (`flow_dt00/common/menu/**` y `cpk_dat/common/menu/general/*.bin`).
- **Flujo como grafo de estados**: cada JSON declara `events` con nombre de
  opción (`0_...`, `1_...`, `proceed`, `return`, etc.) y destino (`to`). Los
  prefijos numéricos son el orden visual de los ítems.
- **Tipo de pantalla**: `data.type` distingue `menu` (lista opciones),
  `process` (transición/lógica sin opciones) y `command` (operación contra
  servicios del juego).
- **Texto separado**: las pantallas referencian claves (`string.title.strTitle`,
  p. ej. `NM4_W_061`) que se resuelven contra `all.str` en el idioma activo.
- **Fondos por contexto**: `bgId` elige un fondo (`BG_ID_EXHIBITION`,
  `BG_ID_CURRENT_MODE`, `BG_ID_LICENSE_MENU`, ...).
- **Estilo visual**: tipografía bitmap propia del motor (`pes_fnt.bin`), texturas
  de piezas comunes (`cmnTexture.bin`), composición por paneles. El layout
  exacto está dentro de los `.bin` empaquetados, así que no se pudo medir.

## 3. Jerarquía del menú principal

Evidencia: `cpk/dt90/test/flow/MenuUnit/MenuUnit.json` (menú unitario del motor)
lista las grandes áreas:

1. Reglamentos de competición (`0_CompeRegulations`)
2. Competición (`1_Compe`)
3. Edición (`2_Edit`)
4. Football Life (`3_FootballLife`)
5. Partido (`4_Match`)
6. Online (`5_Online`)
7. Opciones (`6_Option`)
8. Ajustes (`7_Setting`)
9. Entrenamiento (`8_Training`)

`flow_dt16/common/script/flow/TopMenu/TopMenuNew.json` confirma el hub real con
eventos de primer nivel: exhibición, modo online, modo offline nuevo / cargar /
autocargar, myPES match, edición, opciones, myClub, free lobby, multi lobby,
competición online, live party, información, ajustes online, quick match,
entrenamiento libre, tutorial, demo en loop, myPES y partido por ranking.

**Lectura de diseño**: PES usa un hub central con categorías de primer nivel y
submenús por modo; el estado global (modo actual, datos de usuario) se muestra
en una barra de contexto. Es el patrón "hub → modo → flujo de pantallas" que
Rustball ya tiene con `AppState`/`Screen`.

## 4. Flujo pre-partido de un amistoso

Cadena de transiciones (evidencia: `flow_dt16/common/script/flow/**`):

```
TopMenu/TopMenu              -> Exhibition/ExhibiMatchInit
Exhibition/ExhibiTeamSel      -> Exhibition/LiveData/LiveDataCheck   (proceed)
                                      -> Exhibition/ExhibiMatchMenu
Exhibition/ExhibiMatchMenu   -> Match/MatchSetup
Exhibition/ExhibiGamePlan    -> Exhibition/ExhibiSideSetting
Exhibition/ExhibiSideSetting -> Exhibition/ExhibiPDWeCrack (key config / asistencia)
Match/MatchSideSetting        -> Match/MatchIdle                   (0_match_start)
Match/MatchSetup              -> (return) Match/MatchSystemSetting
```

Detalles:

- `ExhibiTeamSel.json`: `data.type = menu`, `bgId = BG_ID_EXHIBITION`,
  `string.title.strTitle = NM4_W_061`; ofrece `0_pdsetting` y `1_pdselect`
  además de `proceed`/`return`. Es la pantalla de selección de equipo local y
  visitante con opciones de configuración.
- `ExhibiMatchMenu.json` es un `process` que salta directo a `MatchSetup`.
- `ExhibiGamePlan.json` es la antesala de la estrategia (`proceed` →
  `ExhibiSideSetting`).
- `MatchSideSetting.json` es el punto de "empezar partido" (`0_match_start` →
  `MatchIdle`).

**Lectura de diseño**: el pre-partido de PES se organiza como una secuencia de
"tarjetas de decisión" (equipo → datos en vivo → estrategia → lado/ajustes →
inicio), no como un menú único. Cada paso permite volver al anterior.

## 5. Selección de equipo

- `Exhibition/ExhibiTeamSel.json`, `Compe/CompeTeamSel.json`,
  `League/LeagueTeamSel.json`, `Online/Quick/QuickTeamSelect.json`.
- `CompeTeamSelGroupingsChange.json` y `LeagueTeamSelGroupingsChange.json`
  muestran que existe una pantalla de **cambio de agrupamiento** de la lista de
  equipos; `CompeTeamSelTournamentChange.json` agrega el cambio de torneo.
- `rd-ui` ya agrupa por país y división; PES parece seguir el mismo criterio
  (país/competición), pero el orden exacto no se pudo leer de los `.bin`.
- `Common/CmnTeamInfoTeamSelection.json`, `CmnTeamSelectTeamRecord.json` y
  `CmnTeamSelectPlayerRecord.json` confirman una pantalla de **información del
  equipo** con registro del club y de jugadores antes de elegir.

**Lectura de diseño**: lista agrupada + ficha de detalle + confirmación. La
ficha muestra identidad del club (escudo, equipación) y datos (plantilla,
registro), que es justo el panel derecho que implementa Rustball.

## 6. Game Plan / alineación

Evidencia conceptual: `strings/spa_all.str.dec` y los flujos
`Common/CmnModeMainMenuGamePlan.json`, `Common/CmnTeamInfoGameplan.json`,
`Exhibition/ExhibiGamePlan.json`, `Edit/Team/EditTmGamePlan.json`,
`Online/*/MenuGamePlan.json`, `Match/MatchPausePlan.json`.

Conceptos que aparecen en la localización (parafraseados, sin copiar texto):

- **Estrategia** como pantalla madre: formación, instrucciones del equipo,
  jugadores y suplentes.
- **Cambiar formación** en tres contextos: al inicio, con balón y sin balón.
- **Formación ofensiva y defensiva** separadas (`Formación(Ofensivo)`,
  `Formación(Defensivo)`).
- **Formación fluida**: la formación se ajusta según el contexto (inicio, con
  balón, sin balón).
- **Mantener formación / colocación**: prioridad de mantener el esquema o
  desarmarlo para buscar el balón.
- **Suplentes** y **lista de miembros** de la plantilla.
- **Elección de capitán** explícita.
- **Alineación automática** y **once ideal** (la mejor alineación de la liga).
- **Información por puesto** y ayuda de posiciones.
- **Gestión de la plantilla** separada del once: inscribir/desinscribir
  jugadores, datos de plantilla, posición natural, dorsal preferido y hasta 10
  plantillas guardadas.
- **Tácticas favoritas**: una principal y dos secundarias por plantilla.

**Lectura de diseño**: PES separa tres capas que Rustball debe distinguir:

1. **Plantilla** (quién está registrado en el club).
2. **Alineación** (los 11 titulares + banco + capitán para un partido).
3. **Estrategia** (formación y ajustes tácticos que se aplican encima).

Rustball hoy edita la formación y deja que el motor arme el once; la alineación
pasa a ser una capa explícita entre plantilla y estrategia.

## 7. Menú de pausa durante el partido

Evidencia: `Match/MatchPause.json`, `Match/MatchPausePlan.json`,
`Match/MatchPlanHalf.json`, `Match/MatchPlayerSelect.json`,
`Match/MatchRoleSelect.json`, `Match/MatchCamera.json`,
`Match/MatchSystemSetting.json`.

El menú de pausa de PES ofrece, en grupos: reanudar, repetición, cámara, salir,
ajustes del sistema, lista de comandos, selección de equipo, plan táctico y
sustituciones. En el entretiempo aparece un plan dedicado
(`MatchPlanHalf`) y en el partido un `MatchPausePlan`. La selección de jugador
(`MatchPlayerSelect`) y de rol (`MatchRoleSelect`) son pantallas aparte.

**Lectura de diseño**: la pausa es un menú jerárquico con plan táctico y
sustituciones integradas, no un overlay simple. Rustball ya tiene
`PauseMenu` con subs y tácticas; el rediseño visual puede inspirarse en la
separación por grupos.

## 8. Patrones de diseño para aplicar en Rustball

1. **Hub con identidad de modo**: encabezado con título grande, categoría y
   contexto; el resto es contenido.
2. **Lista + ficha de detalle**: nunca mostrar sólo nombres; al resaltar un
   equipo mostrar escudo, nivel, país/división, plantilla y colores.
3. **Selección por tarjetas**: el pre-partido como dos tarjetas enfrentadas y un
   "VS" central, con acciones debajo.
4. **Cancha como superficie de interacción**: alinear sobre la cancha, con
   tokens de jugador, es la metáfora central de PES/FIFA.
5. **Banco visible**: los suplentes son una lista permanente al lado de la
   cancha, con overall y posición.
6. **Capitán explícito**: marca "C" en el token y en la lista.
7. **Auto-alineación como acción primaria**: un botón que resuelve el once por
   overall/posición.
8. **Pistas de botones**: barra inferior con teclas contextuales.
9. **Ratón como ciudadano de primera**: hover en filas/tarjetas/tokens y clic
   para elegir o intercambiar (el diseño de PES es de consola; Rustball suma
   mouse como decisión propia).
10. **Formación separada de once**: cambiar el esquema no debe perder la
    alineación; se reasigna por encaje de puesto.

## 9. Qué se implementó en Rustball

- `crates/rb-ui/src/lineup.rs`: `Lineup` (once en orden de puesto, banco,
  capitán), `LineupBook` (persistencia en `saves/lineups/book.json`), auto-alineación
  por overall y puesto, intercambio titular/banco, capitán, reasignación al
  cambiar de formación.
- `AppState` (rb-ui): alineaciones por equipo, prompt de alineación para la
  consola (`auto`, `cap <dorsal>`, lista de dorsales).
- `rb-app/window_ui.rs`: editor visual de alineación sobre cancha vertical con
  lista de banco, capitán, presets de formación, mouse (hover/clic), teclado y
  gamepad; selector de equipos rediseñado con ficha del club; pre-partido en
  tarjetas con "VS"; intro de partido estilo VS; tema visual azul/cian/dorado.
- El `MatchEngine` recibe la alineación elegida antes del primer paso del
  partido (`apply_lineup`), respetando formación, puestos, banco y capitán.

## 10. Qué no se pudo verificar

- **Layout, colores, tipografías y animaciones exactos** de los menús retail:
  los archivos de menú (`.bin` de piezas, texturas, fuentes) están
  empaquetados/cifrados y no hay herramienta de decodificación en el entorno.
  Sólo se infirió jerarquía y flujo.
- **Texto exacto de las pantallas**: se leyeron conceptos de la tabla de
  localización, pero no se copiaron textos ni se reconstruyó cada pantalla.
- **Orden exacto de grupos** en la selección de equipo de PES: la existencia de
  "groupings change" está verificada; el criterio final de agrupación no.
- **Soporte real de mouse en PES 2017 PC**: no surge de los datos; el diseño de
  PES es de consola. El soporte de mouse de Rustball es una decisión propia.
- **Rueda del mouse en Rustball**: la capa de ventana de `rb-render` sólo
  expone movimiento, clic izquierdo/derecho/medio; no hay evento de rueda. Se
  usan flechas de scroll clickeables en listas largas (selector y banco) y
  navegación por teclado/gamepad.

## 11. Evidencia (rutas)

```
E:\Projects\PES\PES 2017\
  flow_dt16\common\script\flow\TopMenu\TopMenuNew.json
  flow_dt16\common\script\flow\TopMenu\TopMenu.json
  flow_dt16\common\script\flow\Exhibition\ExhibiTeamSel.json
  flow_dt16\common\script\flow\Exhibition\ExhibiGamePlan.json
  flow_dt16\common\script\flow\Exhibition\ExhibiMatchMenu.json
  flow_dt16\common\script\flow\Exhibition\LiveData\LiveDataCheck.json
  flow_dt16\common\script\flow\Match\MatchSetup.json
  flow_dt16\common\script\flow\Match\MatchSideSetting.json
  flow_dt16\common\script\flow\Match\MatchPause.json
  flow_dt16\common\script\flow\Match\MatchPlanHalf.json
  flow_dt16\common\script\flow\Common\CmnModeMainMenuGamePlan.json
  flow_dt16\common\script\flow\Common\CmnTeamInfoGameplan.json
  flow_dt16\common\script\flow\Edit\Team\EditTmGamePlan.json
  flow_dt16\common\script\flow\Edit\Team\EditTmUniformSelect.json
  cpk\dt90\test\flow\MenuUnit\MenuUnit.json
  cpk\dt90\test\flow\StartMenu.json
  cpk\dt90\test\menu\general\game2dDebugController_win.bin
  flow_dt00\common\menu\system\cmnPartsComposite.bin
  flow_dt00\common\menu\font\pes_fnt.bin
  cpk\pesdb\TacticsFormation2.dec
  cpk\pesdb\Tactics2.dec
  cpk\pesdb\PlayerAssignment2.dec
  strings\spa_all.str.dec
  strings\eng_all.str.dec
  game\app\Data\dt20_spa_win.cpk
  PES2017-ANALISIS-COMPLETO.md
  PES2017-VIABILIDAD-COMPETENCIAS.md
  MATCH_RULES_FINDINGS.md
  read_menu_json.py
```

Rustball (implementación):

```
E:\Projects\PES\PES 2017\rustball\
  crates\rb-ui\src\lineup.rs
  crates\rb-ui\src\screen.rs
  crates\rb-ui\src\view.rs
  crates\rb-app\src\window_ui.rs
```
