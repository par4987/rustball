# Arquitectura de Rustball

Documento de referencia de la arquitectura real del juego, tal como está en el
código de este repositorio. Está pensado para el equipo y para la presentación
de la competencia: explica qué hace cada crate, cómo se conectan sin ciclos y
por dónde pasa un dato desde la entrada hasta la pantalla y desde un partido
hasta una temporada.

Convenciones de este documento:

- Todas las rutas son relativas a `rustball/` (la raíz del workspace).
- Cada afirmación está respaldada por el código; se cita `archivo:línea` o el
  módulo/función que lo implementa.
- Los números de línea son una foto del código leído al escribir este documento
  (18/12/2026; los conteos de módulos, pantallas y submódulos del motor se
  revisaron contra el código el 19/12/2026): varios crates están en edición
  concurrente, así que el nombre del módulo o de la función citada al lado es
  la referencia estable.
- Lo que no se pudo determinar leyendo el código se marca explícitamente como
  **desconocido** en la última sección, en vez de inventarlo.
- El detalle del motor de partido tiene su propio documento:
  [PARTIDO.md](PARTIDO.md).

---

## 1. Resumen

Rustball es un juego de fútbol para Windows, offline, escrito en Rust con
contenido propio (equipos, jugadores, escudos y ligas generados por código). El
workspace tiene **8 crates** (`Cargo.toml:3-12`), un solo binario (`rustball`,
definido en `crates/rb-app/Cargo.toml`) y ningún motor de juego externo.

La arquitectura separa tres cosas:

1. **Datos** (`rb-data`) y **competiciones** (`rb-comp`): el mundo editable y el
   estado de una temporada, independientes de cómo se juega un partido.
2. **Simulación** (`rb-sim`): el motor de partido determinista y las reglas.
3. **Presentación** (`rb-render`, `rb-audio`, `rb-ui`) y **aplicación**
   (`rb-app`): cómo se ve, cómo suena, qué pantallas hay y el bucle que une todo.

`rb-core` es la base compartida (matemática, RNG, JSON, fechas, clima).

---

## 2. Mapa de crates

### 2.1 Dependencias reales entre crates

Cada arista sale del `Cargo.toml` del crate consumidor:

| crate | depende de | evidencia |
|---|---|---|
| `rb-core` | *nadie* | `crates/rb-core/Cargo.toml` (sin dependencias) |
| `rb-data` | `rb-core` | `crates/rb-data/Cargo.toml` |
| `rb-comp` | `rb-core`, `rb-data` | `crates/rb-comp/Cargo.toml` |
| `rb-sim` | `rb-core`, `rb-data`, `rb-comp` | `crates/rb-sim/Cargo.toml` |
| `rb-render` | `rb-core` (+ `wgpu`, `winit` para el backend Linux, `glam` declarada sin uso, `pollster` y `softbuffer` no-Windows, de crates.io) | `crates/rb-render/Cargo.toml` |
| `rb-audio` | *nadie* (sólo `std`) | `crates/rb-audio/Cargo.toml` |
| `rb-ui` | `rb-core`, `rb-data`, `rb-comp`, `rb-sim` | `crates/rb-ui/Cargo.toml` |
| `rb-app` | los 7 crates anteriores | `crates/rb-app/Cargo.toml` |

El grafo se puede ordenar por niveles, así que **no hay ciclos**:

```text
rb-core
  ├── rb-data
  │     └── rb-comp
  │           └── rb-sim
  │                 └── rb-ui
  └── rb-render
rb-audio
        (los 7 anteriores) ── rb-app
```

`rb-render` no depende de `rb-data` ni de `rb-sim`, y `rb-sim` no depende de
`rb-render` ni de `rb-ui`: la simulación no sabe cómo se dibuja. `rb-app` es el
único que conoce todo y por eso es el único binario.

### 2.2 Las reglas de dependencia del diseño

`DESIGN.md:24-34` fija qué puede importar cada crate. Los manifiestos actuales
las cumplen salvo un matiz: `DESIGN.md:33` dice que `rb-ui` no debería depender
de `rb-sim` ("idealmente"), pero `crates/rb-ui/Cargo.toml` sí lo declara porque
la UI corre simulación rápida y partidos sin ventana (`rb-ui/src/match_mode.rs`,
`rb-ui/src/career.rs`). No es un ciclo: `rb-sim` no conoce `rb-ui`.

---

## 3. Los ocho crates

### 3.1 `rb-core` — núcleo compartido

**Responsabilidad:** matemática 2D, RNG determinista, JSON propio, fechas y
clima. Regla del proyecto declarada en `crates/rb-core/src/lib.rs:1-4`: no
depende de nada externo; todo el juego compila offline con la toolchain de Rust.

| módulo | qué aporta | referencias |
|---|---|---|
| `math` | `Vec2`, `Rect`, `FixedStep` (paso fijo), `clamp`, `smoothstep` | `crates/rb-core/src/math.rs:8`, `:207`, `:248` |
| `rng` | `Rng` determinista (misma semilla ⇒ misma secuencia) | `crates/rb-core/src/rng.rs:4` |
| `json` | enum `Json`, parser y serializador propios | `crates/rb-core/src/json.rs:9`, `:190` |
| `time` | `GameDate` (fecha del juego, día de semana, días entre fechas) | `crates/rb-core/src/time.rs:8` |
| `weather` | `Weather` y sus factores sobre balón, jugadores y pases | `crates/rb-core/src/weather.rs:4` |

`FixedStep` es la pieza que hace que la simulación sea independiente del frame
rate: el motor le entrega el `dt` real y recibe cuántos pasos fijos ejecutar
(`crates/rb-core/src/math.rs:248-269`).

### 3.2 `rb-data` — modelo del mundo

**Responsabilidad:** modelo de datos editable del juego (equipos, jugadores,
competiciones, reglas, formaciones, estadios), persistencia JSON legible,
validación, generación del mundo de ejemplo e importadores. Todo se puede
editar y serializar (`crates/rb-data/src/lib.rs:1-4`).

| módulo | qué aporta | referencias |
|---|---|---|
| `model` | tipos base: `Position`, `PositionLine`, `Foot`, `Attributes`, `Player`, `TeamColors`, `FormationSlot`, `Formation`, `Tactics`, `Team`, `CompetitionKind`, `CompetitionRules`, `CompetitionFormat`, `Competition`, `Difficulty`, `GameSettings`, `PhysicsSettings` | `crates/rb-data/src/model.rs:41`, `:145`, `:163`, `:284`, `:341`, `:369`, `:385`, `:539`, `:576`, `:673`, `:707`, `:795`, `:835`, `:896`, `:928`, `:973` |
| `world` | `World`: contenedor de todo el universo (equipos, jugadores, competiciones, ajustes, física) y operaciones de edición | `crates/rb-data/src/world.rs:42-52` |
| `formation` | contextos de formación (inicio / con pelota / sin pelota), validación y utilidades de edición | `crates/rb-data/src/formation.rs:27`, `:93` |
| `stadium` | modelo de estadio: gradas, asientos, techo, césped, instalaciones, mejoras, economía e hinchada | `crates/rb-data/src/stadium.rs:262`, `:649`, `:732` |
| `lifecycle` | desarrollo, retiro y camada de juveniles entre temporadas | `crates/rb-data/src/lifecycle.rs:159`, `:192`, `:1015` |
| `positions` | posiciones secundarias: afinidad entre puestos, consultas y generación determinista | `crates/rb-data/src/positions.rs` |
| `kit` | identidad y resolución de equipaciones: color (`Rgb`, `Lab`, ΔE00), alternativas, elección de los cuatro kits del partido y del árbitro | `crates/rb-data/src/kit.rs` |
| `training` | catálogo único de entrenamiento compartido con `rb-sim` y `rb-ui`: `TrainingDrill`, `TrainingDifficulty` y `Medal` | `crates/rb-data/src/training.rs` |
| `injury` | parte médico compartido: `InjuryKind`, `Injury` y `InjuryBook` (bajas por equipo y jugador) con el JSON histórico de los guardados | `crates/rb-data/src/injury.rs` |
| `sample` | mundo de ejemplo determinista (`World::sample`) | `crates/rb-data/src/sample.rs`; `crates/rb-data/src/world.rs:75-77` |
| `league_data`, `pyramid`, `presets`, `international`, `modern` | datos y construcción de ligas, pirámide de competiciones, presets, selecciones y equipos modernos | declarados en `crates/rb-data/src/lib.rs:6-21` |
| `import` | importación de planteles desde JSON/CSV provistos por el usuario | `crates/rb-data/src/import.rs:85`, `:149` |
| `jsonable` | macros y helpers de serialización (`impl_json_struct!`, `field`) | `crates/rb-data/src/jsonable.rs:10`, `:19` |

`league_data` es el único módulo privado (`mod league_data` en
`crates/rb-data/src/lib.rs:10`); el resto es público y se reexporta en
`crates/rb-data/src/lib.rs:23-28`.

`World` es la fuente de verdad del juego: se guarda y carga como JSON y es lo
que edita el editor (`crates/rb-data/src/world.rs:39-52`).

### 3.3 `rb-comp` — competiciones y temporadas

**Responsabilidad:** fixtures, tablas, llaves eliminatorias, temporada completa,
formatos personalizados, draft, series, escalera y torneo local. No simula
partidos: recibe resultados ya jugados y mantiene el estado de la competición
(`crates/rb-comp/src/lib.rs:1-4`).

| módulo | qué aporta | referencias |
|---|---|---|
| `fixtures` | calendario round-robin ida/vuelta y fechas semanales | `crates/rb-comp/src/fixtures.rs:17`, `:70`, `:85` |
| `table` | `LeagueTable` y `TableEntry` con desempates | `crates/rb-comp/src/table.rs:37`, `:65`, `:115` |
| `knockout` | `KnockoutTie`, `KnockoutBracket`, agregado, penales, tercer puesto | `crates/rb-comp/src/knockout.rs:8`, `:150`, `:243`, `:325` |
| `form` | forma reciente, rachas y tabla local/visitante | `crates/rb-comp/src/form.rs:39`, `:162`, `:390` |
| `season` | `Season`, `CompetitionSeason`, `SeasonConfig`, `SeasonReport`: calendario, resultados, cierre, ascensos/descensos y cupos continentales | `crates/rb-comp/src/season.rs:150`, `:183`, `:240`, `:255`, `:723`, `:924` |
| `custom` | `CustomCompetitionSpec`: formato definido por el usuario | `crates/rb-comp/src/custom.rs:8` |
| `draft`, `series`, `ladder` | draft serpentina de dos mánagers, serie al mejor de X y escalera por divisiones | `crates/rb-comp/src/draft.rs`; `crates/rb-comp/src/series.rs`; `crates/rb-comp/src/ladder.rs` |
| `local` | torneo local de 2 a 4 humanos (liga, llave o grupos + llave), relleno con IA hasta 8 equipos, ida/vuelta, penales para desempatar y guardado JSON | `crates/rb-comp/src/local.rs` |
| `result` | `MatchResult` (goles y penales) | `crates/rb-comp/src/result.rs:6` |

Una `Season` se puede serializar/deserializar (`crates/rb-comp/src/season.rs:987`,
`:998`) y guardar en disco (`:1019`, `:1031`), que es lo que usan la carrera y la
competición guardada.

### 3.4 `rb-sim` — motor de partido

**Responsabilidad:** simulación de partido (física, IA, reglas, set pieces,
playbook, tanda de penales, entrenamiento y academia, escenarios) y modelos
tácticos. Es el crate más grande y el corazón jugable
(`crates/rb-sim/src/lib.rs:1-6`).

| módulo | qué aporta | referencias |
|---|---|---|
| `engine` | `MatchEngine`: reloj, fases, IA, reglas, sustituciones, penales; loop de paso fijo; `MatchStats`, `MatchScore`, `MatchPhase`, `RestartKind`, `PlayerRating` | `crates/rb-sim/src/engine.rs:839`, `:495`, `:485`, `:267`, `:248`, `:469`, `:2498` |
| `player` | `MatchPlayer`, `MatchTeam` y `build_match_team` (once + banco) | `crates/rb-sim/src/player.rs:40`, `:293`, `:458` |
| `ball` | física del balón (`MatchBall`, gravedad, spin, sub-pasos a 240 Hz) | `crates/rb-sim/src/ball.rs:13`, `:22`, `:34`, `:146` |
| `input` | `PlayerInput` y enums de acciones (`ShotKind`, `PassKind`, `KeeperAction`) | `crates/rb-sim/src/input.rs:7`, `:19`, `:37`, `:85` |
| `ai`, `decisions` | roles de IA y árboles de decisión; parámetros por dificultad | `crates/rb-sim/src/ai.rs`, `crates/rb-sim/src/decisions.rs` |
| `tactics`, `coach` | instrucciones de equipo, órdenes por jugador, presets, `MatchPlan`; entrenador IA (`AiCoach`) | `crates/rb-sim/src/tactics.rs:172`, `:366`, `:505`, `:977`; `crates/rb-sim/src/coach.rs:365` |
| `offball`, `positioning`, `spatial` | IA sin balón, posicionamiento por situación y control espacial del campo | `crates/rb-sim/src/offball.rs`, `crates/rb-sim/src/positioning.rs`, `crates/rb-sim/src/spatial.rs` |
| `rules`, `discipline` | evaluaciones puras de reglas (mano, DOGSO, juego peligroso) y criterio disciplinario (Ley 12) | `crates/rb-sim/src/rules.rs:153`, `:265`; `crates/rb-sim/src/discipline.rs:56` |
| `setpiece`, `geometry` | ejecutores de pelota parada; geometría oficial de la cancha | `crates/rb-sim/src/setpiece.rs:19`, `:108`; `crates/rb-sim/src/geometry.rs:5-15` |
| `playbook` | jugadas preparadas de pelota parada: biblioteca, asignación por contexto y transición de salida | `crates/rb-sim/src/playbook.rs` |
| `skills` | habilidades de jugador con efecto en el motor (pase incisivo, trivela, anticipación, cabezazo, líder, penales, reflejos de arquero…) | `crates/rb-sim/src/skills.rs` |
| `emotion` | moral de equipo por eventos, decaimiento, reset parcial y efecto acotado en las decisiones | `crates/rb-sim/src/emotion.rs` |
| `scenario` | `ScenarioSpec`, objetivos y evaluación con estrellas de los escenarios de práctica | `crates/rb-sim/src/scenario.rs` |
| `fitness`, `injury` | cansancio y lesiones persistentes | `crates/rb-sim/src/fitness.rs`, `crates/rb-sim/src/injury.rs` |
| `kits`, `transition` | colores de kits en cancha (árbitro) y transición defensiva | `crates/rb-sim/src/kits.rs`, `crates/rb-sim/src/transition.rs` |
| `quick` | simulación rápida y estadística para temporadas (`quick_simulate`) | `crates/rb-sim/src/quick.rs:101` |
| `training` | entrenamiento jugable y academia (`TrainingAcademy`, drills, arena libre) con la misma física | `crates/rb-sim/src/training.rs` |
| `events` | eventos del partido (`MatchEventKind`, `CardKind`, `CardReason`, `GoalDisallowedReason`) | `crates/rb-sim/src/events.rs:8`, `:88`, `:105`, `:139` |

El motor tiene cinco submódulos privados que comparten sus campos internos,
declarados con `#[path]` en `crates/rb-sim/src/engine.rs:51-72`:
`engine_actions.rs` (acciones estilo PES), `engine_realism.rs` (recepción de
pases, arqueros, apoyo y presión), `engine_wave6.rs` (árbitro, precisión de
pases, barridas, apuntado, saque del medio), `engine_contact.rs` (barridas que
tocan, separación de cuerpos y faltas derivadas del contacto real) y
`scenario.rs` (estado inicial, objetivos y código de los escenarios de
práctica).

`rb-sim` depende de `rb-comp` porque el marcador del motor se convierte en
`rb_comp::MatchResult` (`MatchScore::to_result`, `crates/rb-sim/src/engine.rs:256-263`).

### 3.5 `rb-render` — render software y ventana

**Responsabilidad:** dibujar en un framebuffer de píxeles, rasterizar 3D por
software, armar la escena del partido, el HUD y los menús, abrir la ventana
nativa y presentar el resultado por software o por GPU (`crates/rb-render/src/lib.rs:1-16`).

Depende sólo de `rb-core` a nivel de crates del juego, más `wgpu`, `winit`,
`glam`, `pollster` y `softbuffer` (sólo no-Windows) de crates.io
(`crates/rb-render/Cargo.toml`). En el código actual `winit` y `softbuffer` sí
se usan, en el backend de ventana de Linux (`crates/rb-render/src/window.rs:1409-1430`);
**`glam` está declarada y no se usa** (no aparece en `src/` ni en `examples/`).
En Windows la ventana es Win32 por FFI directa y la GPU es `wgpu`. El comentario
de `lib.rs` que dice "sin crates externos" quedó desactualizado respecto de
`gpu.rs` y del backend Linux.

| módulo | qué aporta | referencias |
|---|---|---|
| `framebuffer` | `Framebuffer` de píxeles `0x00RRGGBB` + primitivas 2D | `crates/rb-render/src/framebuffer.rs:6` |
| `color` | representación de color | `crates/rb-render/src/color.rs` |
| `text` | fuente bitmap 5x7 propia | `crates/rb-render/src/text.rs` |
| `pitch` | cancha, cámara con perspectiva, jugadores, balón, HUD clásico | `crates/rb-render/src/pitch.rs:20-22`, `:104`, `:731` |
| `raster3d` | rasterizador 3D por software: mallas, z-buffer, culling, iluminación, recorte del plano cercano | `crates/rb-render/src/raster3d.rs:165`, `:454`, `:880` |
| `model3d` | modelos low-poly desde primitivas (jugador humanoide) | `crates/rb-render/src/model3d.rs` |
| `gpu` | contexto `wgpu`: `GpuContext`, `GpuPresenter`, `GpuVertex`, conversión de mallas y post-proceso en el shader de presentación | `crates/rb-render/src/gpu.rs:7`, `:672`, `:903`, `:1053`, `:1341`, `:1584`, `:484` |
| `window` | ventana nativa: Win32 por FFI (`user32`/`gdi32`/`kernel32`) con presentación DIB, y backend Linux sobre `winit`/`softbuffer`; eventos de entrada | `crates/rb-render/src/window.rs:18`, `:162`, `:189`, `:195`, `:1188`, `:1409-1430` |
| `hud`, `hud_modern` | HUD por widgets y HUD híbrido moderno (cursor, anillo, radar) | `crates/rb-render/src/hud.rs`, `crates/rb-render/src/hud_modern.rs` |
| `menu`, `menu_match` | lenguaje visual de menús y fondo animado de fútbol | `crates/rb-render/src/menu.rs`, `crates/rb-render/src/menu_match.rs` |
| `presentation` | festejo, tarjetas, sustitución, flash de gol, transición, intro, repetición, momentos | `crates/rb-render/src/presentation.rs:66`, `:227`, `:564`, `:727`, `:1015`, `:1369` |
| `post`, `fx`, `weather` | post-proceso (color, viñeta, bloom) compartido por software y GPU, efectos de escena y partículas de clima | `crates/rb-render/src/post.rs`, `crates/rb-render/src/fx.rs`, `crates/rb-render/src/weather.rs` |
| `stadium` | cielo, tribunas, público, carteles y torres de luz | `crates/rb-render/src/stadium.rs:32`, `:1213` |
| `sprite`, `crest` | figuras de jugador/balón y escudos procedurales | `crates/rb-render/src/sprite.rs`, `crates/rb-render/src/crest.rs` |
| `scale`, `display`, `gamepad`, `ui` | escalado con aspecto, opciones de pantalla, XInput, widgets de interfaz | `crates/rb-render/src/scale.rs:40`; `crates/rb-render/src/gamepad.rs`; `crates/rb-render/src/ui.rs` |

### 3.6 `rb-audio` — audio sintetizado

**Responsabilidad:** sintetizar todos los sonidos y la música, mezclarlos y
reproducirlos, y convertir el estado del partido en relato y voz. No depende de
ningún crate (ni siquiera de `rb-core`): sólo `std` y FFI a `winmm` en Windows
(`crates/rb-audio/Cargo.toml`; `crates/rb-audio/src/lib.rs:1-4`).

| módulo | qué aporta | referencias |
|---|---|---|
| `lib` | `AudioEngine`, `Sound`, `AudioBus`, `CrowdMood`, `CrowdReaction`, `AmbienceKind`; fachada pública | `crates/rb-audio/src/lib.rs:122`, `:129`, `:189`, `:223`, `:297`, `:414`, `:472` |
| `synth` | síntesis determinista de efectos, tribuna, clima, música y foley | `crates/rb-audio/src/synth.rs:162`, `:933`, `:1176`, `:1307`, `:1771`, `:1910` |
| `mixer` | mezcla de one-shots + ambiente, buses, ducking, limitador; PCM 16-bit | `crates/rb-audio/src/mixer.rs:20`, `:283`, `:858` |
| `backend` | salida Win32 `waveOut` (winmm) por FFI, triple buffering; stub en otras plataformas | `crates/rb-audio/src/backend.rs:1-5`, `:113`, `:158` |
| `voice` | voz TTS del relato: backends (Piper neuronal local, SAPI, texto), caché por frase, cola por prioridad, síntesis asíncrona | `crates/rb-audio/src/voice.rs:184`, `:230`, `:341`, `:371`, `:493`, `:642`, `:780` |
| `commentary` | cola de líneas de relato con timestamp | `crates/rb-audio/src/commentary.rs:79`, `:169` |
| `narrative` | relato con contexto (posesión, pases, dureza, ritmo, momentum, torneo) | `crates/rb-audio/src/narrative.rs:96`, `:390` |
| `stadium`, `crowd` | capa semántica del estadio (`StadiumEvent`, `Scoreline`, cantos) y escala de hinchada | `crates/rb-audio/src/stadium.rs`; `crates/rb-audio/src/crowd.rs` |
| `numbers`, `playlist`, `settings`, `wav` | números en palabras, playlists con crossfade, configuración persistida y WAV PCM | `crates/rb-audio/src/settings.rs`; `crates/rb-audio/src/wav.rs` |

### 3.7 `rb-ui` — pantallas, modos y lógica de interfaz

**Responsabilidad:** toda la lógica de pantallas y modos offline, el editor, la
carrera y los flujos de juego, **sin dibujar nada**. `AppState` mantiene el
mundo, la pantalla actual y los borradores; `ScreenView` describe qué mostrar
(`crates/rb-ui/src/lib.rs:1-5`).

| módulo | qué aporta | referencias |
|---|---|---|
| `screen` | `Mode`, `Screen` (55 pantallas), `AppState`, `Action`/`Command`/`MenuItem`, `activate`, `ALL_SCREENS` | `crates/rb-ui/src/screen.rs:39`, `:77`, `:311`, `:239`, `:414`, `:438`, `:567`, `:2063` |
| `view` | `ScreenView`: contrato entre la lógica y cualquier frontend (título, detalle, menú, mensaje, prompt) | `crates/rb-ui/src/view.rs:21`, `:76` |
| `hub`, `main_menu` | modelo visual de menús: tarjetas, grilla, foco, transición, panel de estado y atajos | `crates/rb-ui/src/hub.rs:15`, `:425`; `crates/rb-ui/src/main_menu.rs:295` |
| `career`, `career_events` | carrera de técnico multi-temporada (avance por jornadas, mercado, objetivos, pasaje de temporada) y la semana de trabajo: decisiones, charla, cuerpo técnico, confianza de la dirigencia y ofertas de selecciones | `crates/rb-ui/src/career.rs`; `crates/rb-ui/src/career_events.rs` |
| `legend` | modo "Ser leyenda": carrera de un jugador creado por el usuario | `crates/rb-ui/src/legend.rs` |
| `competition_mode`, `competition_editor` | jugar una competición completa y editarla/crear una a medida | `crates/rb-ui/src/competition_mode.rs`; `crates/rb-ui/src/competition_editor.rs` |
| `prematch`, `gameplan`, `formation_editor`, `lineup` | previa del partido, estrategia completa, editor de formación con 3 contextos y alineaciones | `crates/rb-ui/src/prematch.rs`; `crates/rb-ui/src/gameplan.rs`; `crates/rb-ui/src/formation_editor.rs`; `crates/rb-ui/src/lineup.rs` |
| `match_mode`, `multiplayer`, `setpiece`, `playbook`, `training`, `academy`, `party`, `scenarios`, `profile` | simulación de partidos, multijugador local, HUD de pelota parada, editor de jugadas preparadas, entrenamiento, academia, reglas party, escenarios de práctica y perfil local con medallas | `crates/rb-ui/src/match_mode.rs:96`; `crates/rb-ui/src/multiplayer.rs`; `crates/rb-ui/src/setpiece.rs`; `crates/rb-ui/src/playbook.rs`; `crates/rb-ui/src/training.rs`; `crates/rb-ui/src/academy.rs`; `crates/rb-ui/src/party.rs`; `crates/rb-ui/src/scenarios.rs`; `crates/rb-ui/src/profile.rs` |
| `transfers`, `contracts`, `awards` | mercado y negociaciones, contratos/salarios/lesiones, premios y récords | `crates/rb-ui/src/transfers.rs`; `crates/rb-ui/src/contracts.rs`; `crates/rb-ui/src/awards.rs` |
| `editor`, `edit_fields`, `fields` | operaciones de edición sobre `World`, catálogos de campos editables y parseo/validación de valores | `crates/rb-ui/src/editor.rs`; `crates/rb-ui/src/edit_fields.rs`; `crates/rb-ui/src/fields.rs` |
| `picker`, `save`, `settings`, `kits`, `coach`, `text` | selectores masivos, guardado/carga, ajustes, elección de kits, entrenador rival y utilidades de texto | `crates/rb-ui/src/picker.rs`; `crates/rb-ui/src/save.rs`; `crates/rb-ui/src/settings.rs`; `crates/rb-ui/src/kits.rs`; `crates/rb-ui/src/coach.rs` |

Los 38 módulos se declaran en `crates/rb-ui/src/lib.rs:7-44` y se reexportan en
el resto del archivo; el frontend sólo consume esa API pública.

### 3.8 `rb-app` — el binario

**Responsabilidad:** unir todo. Es el binario `rustball`
(`crates/rb-app/Cargo.toml`) y tiene dos frontends: consola y ventana, además de
la CLI.

| módulo | qué aporta | referencias |
|---|---|---|
| `main` | punto de entrada: junta argumentos y llama a `cli::run` | `crates/rb-app/src/main.rs:20-28` |
| `cli` | parseo de argumentos y comandos no interactivos: `help`, `version`, `demo`, `sim`, `play`, `snapshot`, `watch`, `season`, `editor`, `career` | `crates/rb-app/src/cli.rs:11-36` |
| `window_ui` | frontend de ventana: dibuja las pantallas de `rb-ui` y corre partidos jugables con el motor; también genera las capturas de QA | `crates/rb-app/src/window_ui.rs:1-2`, `:106`, `:1016` |
| `player_model` | malla humana por lofts, rostro, pelo/barba, arquetipos y LOD con fundido según el tamaño en pantalla | `crates/rb-app/src/player_model.rs` |
| `console` | frontend de consola interactivo para los menús | `crates/rb-app/src/console.rs:11` |
| `controls` | perfiles de control de teclado y gamepad (PES por defecto, Clásico) | `crates/rb-app/src/controls.rs` |
| `match_wire` | conexión partido ↔ presentación: kits, carteles de reglamento, relato, subtítulos y voz | `crates/rb-app/src/match_wire.rs` |
| `match_data`, `input_buffer` | datos del panel de pausa/entretiempo (estadísticas, fatiga, momentum) y buffer de intenciones por ranura | `crates/rb-app/src/match_data.rs`; `crates/rb-app/src/input_buffer.rs` |
| `summary_data` | detalle de los cambios para el resumen final: resuelve los eventos de sustitución contra el plantel y clasifica el motivo (táctico, lesión, arquero expulsado) | `crates/rb-app/src/summary_data.rs` |
| `player_model`, `player_rig`, `player_anim`, `player_layers`, `scene3d` | malla 3D del jugador, esqueleto, animación, capas y dibujo 3D compartido entre escenas | `crates/rb-app/src/player_model.rs`; `crates/rb-app/src/player_rig.rs`; `crates/rb-app/src/player_anim.rs`; `crates/rb-app/src/player_layers.rs`; `crates/rb-app/src/scene3d.rs` |
| `hud_rules`, `setpiece_ui`, `kit_setup`, `formation_screen`, `display`, `audio_settings` | HUD de reglamento, UI de pelota parada, editor de equipaciones, pantalla de formación, configuración de pantalla y de audio | `crates/rb-app/src/hud_rules.rs`; `crates/rb-app/src/setpiece_ui.rs`; `crates/rb-app/src/kit_setup.rs`; `crates/rb-app/src/formation_screen.rs`; `crates/rb-app/src/display.rs`; `crates/rb-app/src/audio_settings.rs` |

Los 22 módulos se declaran en `crates/rb-app/src/main.rs:3-24`.

---

## 4. Flujo de datos de un frame

Un frame de Rustball siempre tiene la misma forma: **entrada → actualización de
estado → dibujo → presentación**. Cambia qué estado se actualiza (menú o
partido) y qué se dibuja.

### 4.1 Frame de menú (ventana)

El bucle principal de la ventana está en `window_ui::run`
(`crates/rb-app/src/window_ui.rs:106`), y su ciclo es:

1. **Entrada.** `window.poll_events()` devuelve `InputEvent`
   (`Key`, `KeyUp`, `Char`, `MouseMove`, `MouseDown`, `MouseUp`, `Resize`,
   `Close`, …; ver `crates/rb-render/src/window.rs:162-188`) y se traduce a
   acciones de `rb-ui` (`handle_key`, `crates/rb-app/src/window_ui.rs:593`).
   Los gamepads se leen con `window.poll_gamepads()`
   (`crates/rb-render/src/window.rs:210`).
2. **Actualización.** La acción se aplica a `AppState`
   (`crates/rb-ui/src/screen.rs:567`): navegación, activación de ítems
   (`AppState::activate`, `:2063`) y edición del mundo.
3. **Modelo de vista.** `rb-ui` produce una `ScreenView`
   (`crates/rb-ui/src/view.rs:21`) o los modelos de layout
   (`hub::CardGrid`, `main_menu::MainMenuLayout`).
4. **Dibujo.** `render_screen` (`crates/rb-app/src/window_ui.rs:4775`) pinta
   todo en el `Framebuffer` (`crates/rb-render/src/framebuffer.rs:6`) con las
   primitivas 2D, texto bitmap y paneles de `rb-render`.
5. **Presentación.** `window.present(&fb)` (`crates/rb-app/src/window_ui.rs:556`;
   API en `crates/rb-render/src/window.rs:215`) y una pausa de ~16 ms para
   limitar a ~60 fps (`crates/rb-app/src/window_ui.rs:557`).

### 4.2 Frame de partido jugable

El partido con control humano lo corre `play_match`
(`crates/rb-app/src/window_ui.rs:9469`). Su ciclo es:

1. **Entrada de teclado/mouse/gamepad.** `window.poll_events()`
   (`crates/rb-app/src/window_ui.rs:9651`) se mapea con los perfiles de
   `controls.rs` a un `ActionSet` y de ahí a `rb_sim::PlayerInput`
   (`crates/rb-app/src/window_ui.rs:9112`; tipo en
   `crates/rb-sim/src/input.rs:85`). Cada ranura humana lo inyecta con
   `engine.apply_input_slot(slot, input)`
   (`crates/rb-app/src/window_ui.rs:9981`; API en
   `crates/rb-sim/src/engine.rs:1992`).
2. **Simulación de paso fijo.** `engine.step(dt)`
   (`crates/rb-app/src/window_ui.rs:10396`; API en
   `crates/rb-sim/src/engine.rs:2471`) acumula el tiempo real en
   `FixedStep` (`crates/rb-core/src/math.rs:248`) y ejecuta 0..N
   `fixed_update` de 1/60 s cada uno (`crates/rb-sim/src/engine.rs:2498`).
   El reloj del partido avanza con `time_scale` (12× por defecto,
   `crates/rb-sim/src/engine.rs:51-55`), mientras que la física del balón corre
   en sub-pasos de 240 Hz (`crates/rb-sim/src/ball.rs:22`, `:146`;
   `crates/rb-sim/src/engine.rs:2585-2591`).
3. **Audio y presentación derivada.** El estado del motor alimenta el relato,
   la tribuna y los carteles (`match_wire.rs`, `hud_rules.rs`), y el audio se
   mezcla hacia `waveOut` (`crates/rb-audio/src/backend.rs:158`).
4. **Dibujo.** Se pinta la escena: estadio/cancha (`rb-render/src/stadium.rs`,
   `pitch.rs`), jugadores 3D (`scene3d.rs` + `player_model.rs`), HUD
   (`hud.rs`, `hud_modern.rs`), carteles y overlays.
5. **Presentación.** Si hay mallas 3D y GPU:
   `window.present_scene_with_overlays(fb, &gpu_meshes, &overlays)`
   (`crates/rb-app/src/window_ui.rs:10891`; API en
   `crates/rb-render/src/window.rs:234` y `crates/rb-render/src/gpu.rs:1067`).
   Si no: `window.present(fb)` (`crates/rb-app/src/window_ui.rs:10893`).
   Después, ~16 ms de espera (`:10895`).

La pausa no congela la presentación: el menú de pausa se dibuja encima
(`draw_pause_menu`, `crates/rb-app/src/window_ui.rs:7225`) y permite tácticas,
cambios y Game Plan en vivo.

### 4.3 Camino de presentación: software y GPU

Hay dos caminos y el segundo es opcional:

- **Software (siempre disponible).** El `Framebuffer` RGBA/`0x00RRGGBB` se
  copia a un DIB de 32 bits y se pinta en la ventana con GDI
  (`BitBlt`/`StretchBlt`, `crates/rb-render/src/window.rs:1188-1263`). El
  escalado a la ventana preserva el aspecto con letterbox/pillarbox, y
  `fit_rect` es la única fuente de verdad del rectángulo destino
  (`crates/rb-render/src/scale.rs:40`).
- **GPU (`wgpu`).** El framebuffer 2D se sube como textura y las mallas 3D se
  envían como vértices (`GpuVertex`, `crates/rb-render/src/gpu.rs:1341`) a un
  pipeline con z-buffer propio; `GpuPresenter` cachea pipeline, bind group y
  texturas entre frames (`crates/rb-render/src/gpu.rs:672`), y
  `present_scene_with_overlays` recorta las mallas fuera de los paneles de UI
  (`:1067`, `:1240`, `:1263`). Si no hay GPU, `GpuPresenter::new` devuelve
  `None` (`:689`) y todo cae al camino software.

La escena 3D se puede rasterizar por software
(`crates/rb-render/src/raster3d.rs:880`) o convertir a vértices GPU
(`mesh_to_gpu_vertices`, `crates/rb-render/src/gpu.rs:1584`) según el mismo
`Scene3D` (`crates/rb-app/src/scene3d.rs`).

---

## 5. Flujo de datos de un partido completo

1. **Menú.** El usuario elige un modo en `AppState`
   (`crates/rb-ui/src/screen.rs:567`). Para un amistoso se arma la pantalla
   `FriendlySetup` y el frontend de ventana llama a `launch_friendly`
   (`crates/rb-app/src/window_ui.rs:938`); para competición/carrera, el flujo
   equivalente guarda el resultado en la temporada.
2. **Creación del motor.** `play_match` arma `MatchConfig` con los equipos, las
   `CompetitionRules`, la física del mundo y una semilla
   (`crates/rb-app/src/window_ui.rs:9474-9481`). `MatchEngine::new`
   (`crates/rb-sim/src/engine.rs:1009`) construye los dos `MatchTeam` con
   `build_match_team` (`crates/rb-sim/src/player.rs:458`), resuelve kits y
   árbitro (`:1023`), deriva las instrucciones tácticas (`:1030-1033`) y hace el
   saque inicial (`:1132`).
3. **Previa.** Se aplican los planes tácticos guardados
   (`rb_ui::apply_match_plans`, `crates/rb-app/src/window_ui.rs:9508`;
   definición en `crates/rb-ui/src/prematch.rs`) y, si está activo, el
   entrenador IA del rival (`attach_match_coaches`,
   `crates/rb-app/src/window_ui.rs:9440-9511`; `AiCoach` en
   `crates/rb-sim/src/coach.rs:365`).
4. **Partido.** El bucle de la sección 4.2 avanza el motor hasta
   `MatchPhase::Finished` (`crates/rb-sim/src/engine.rs:495-506`), pasando por
   saques, reinicios, penales y tanda (ver
   [PARTIDO.md](PARTIDO.md)).
5. **Cierre.** `finish_match` copia el marcador y los penales a `MatchScore`
   (`crates/rb-sim/src/engine.rs:11505-11517`), `result()` lo expone
   (`:2490`) y `MatchScore::to_result` lo convierte en `rb_comp::MatchResult`
   (`:256-263`; tipo en `crates/rb-comp/src/result.rs:6`).
6. **Competición.** `Season::record_result`
   (`crates/rb-comp/src/season.rs:723`) busca el partido y actualiza tabla
   (`LeagueTable::record`, `crates/rb-comp/src/table.rs:65`) o llave
   (`KnockoutBracket::record_leg`, `crates/rb-comp/src/knockout.rs:217`). Al
   terminar la temporada, `Season::finish` (`crates/rb-comp/src/season.rs:924`)
   produce un `SeasonReport` (`:255`) con campeones, clasificados,
   ascensos/descensos y cupos continentales.
7. **Carrera / guardado.** `rb-ui` consume ese reporte en `career.rs` y
   persiste el mundo y la temporada en `saves/` (`crates/rb-ui/src/save.rs`).

Cuando el partido se simula sin ventana (temporadas, carrera, otros equipos de
la fecha), se usa el motor detallado en modo headless
(`rb_ui::simulate_match`, `crates/rb-ui/src/match_mode.rs:96-105`) o la
simulación rápida `rb_sim::quick_simulate`
(`crates/rb-sim/src/quick.rs:101-144`), que genera un marcador plausible con
fuerza de plantel, Poisson, alargue y penales. La carrera usa el motor detallado
para el partido del equipo propio y el rápido para el resto
(`crates/rb-ui/src/career.rs:1-30`).

---

## 6. Subsistemas clave

### 6.1 Motor de partido (`rb-sim`)

- **Paso fijo y determinismo.** `FIXED_DT = 1/60`
  (`crates/rb-sim/src/engine.rs:51`), `FixedStep`
  (`crates/rb-core/src/math.rs:248`) y un `Rng` sembrado con la semilla del
  partido (`crates/rb-sim/src/engine.rs:1131`). Misma semilla ⇒ mismo partido
  (test `same_seed_same_result`, `crates/rb-sim/src/engine.rs:11865`).
- **Fases.** `MatchPhase` (`crates/rb-sim/src/engine.rs:495-506`): saque,
  juego, reinicio, penal, set piece humano, entretiempo, descanso del alargue,
  tanda y final.
- **Un tick.** `fixed_update` (`crates/rb-sim/src/engine.rs:2498-2640`)
  despacha por fase, actualiza entrenadores, IA, árbitro, momentum, movimiento,
  física del balón, posesión, reglas, atajadas, estadísticas, sustituciones y
  reloj. El orden exacto está en PARTIDO.md.
- **Física.** Balón con gravedad, spin y roce por clima
  (`crates/rb-sim/src/ball.rs`), jugadores con aceleración/giro y stamina
  (`crates/rb-sim/src/player.rs`, `crates/rb-sim/src/fitness.rs`).
- **IA en capas.** Decisión del que tiene el balón (`owner_decision`,
  `crates/rb-sim/src/engine.rs:7230`), objetivo de cada jugador
  (`compute_target`, `:5569`), IA sin balón (`crates/rb-sim/src/offball.rs`),
  posicionamiento por situación (`crates/rb-sim/src/positioning.rs`), control
  espacial (`crates/rb-sim/src/spatial.rs`), árboles de decisión
  (`crates/rb-sim/src/decisions.rs`), entrenador (`crates/rb-sim/src/coach.rs`)
  y dificultad (`crates/rb-sim/src/ai.rs`).
- **Reglas.** El motor implementa las leyes del juego en `engine.rs` (offside,
  faltas, tarjetas, manos, penales, reinicios, reloj…) con evaluaciones puras
  en `rules.rs` (`assess_handball`, `dogso_score`, `high_foot_dangerous`,
  `tackle_is_reckless`, …) y criterio disciplinario en `discipline.rs`.
- **Set pieces.** `RestartKind` (`crates/rb-sim/src/engine.rs:485`), ejecución
  en `execute_restart` (`:3418`), ventana de decisión humana en `SetPiece` con
  `enter_set_piece` (`:3743`) y `take_set_piece` (`:4416`); el ejecutor y su
  habilidad viven en `crates/rb-sim/src/setpiece.rs`.

### 6.2 Render (`rb-render` + `rb-app`)

- **Framebuffer software** con primitivas 2D
  (`crates/rb-render/src/framebuffer.rs:6`).
- **Rasterizador 3D** con recorte cerca, z-buffer, culling, normales suavizadas
  e iluminación Blinn-Phong (`crates/rb-render/src/raster3d.rs:1-20`, `:880`).
- **Escena de partido**: cámara que proyecta la cancha de 105×68 m a píxeles
  (`crates/rb-render/src/pitch.rs:20-22`, `:104`), estadio antes de la cancha
  (`crates/rb-render/src/stadium.rs:1-20`, `:1213`), sprites y sombras,
  HUD clásico y moderno.
- **Menús**: lenguaje visual propio sin assets externos
  (`crates/rb-render/src/menu.rs`), fondo animado de fútbol
  (`crates/rb-render/src/menu_match.rs`) y modelos de layout en `rb-ui`.
- **Ventana Win32**: FFI directa a `user32`/`gdi32`/`kernel32`, presentación por
  DIB, traducción de mensajes a `InputEvent`
  (`crates/rb-render/src/window.rs:1-14`, `:162`, `:1188`).
- **GPU**: `wgpu` para textura 2D + mallas 3D con z-buffer y overlays
  (`crates/rb-render/src/gpu.rs:672`, `:1067`), con fallback software.

### 6.3 Audio (`rb-audio`)

- **Síntesis** determinista y pura (xorshift con semilla fija, sin reloj ni
  estado global) de efectos, tribuna, clima, música y foley
  (`crates/rb-audio/src/synth.rs:1-6`, `:162`).
- **Mezcla** con 16 voces, buses independientes (efectos, tribuna, canto,
  clima, música, voz), ducking cruzado y limitador; entrega PCM 16-bit
  (`crates/rb-audio/src/mixer.rs:20`, `:283`, `:858`).
- **Salida** Win32 `waveOut` con triple buffering, sin crates
  (`crates/rb-audio/src/backend.rs:1-5`, `:113`, `:158`).
- **Voz / TTS** del relato: caché por frase, cola por prioridad, backends
  Piper (neuronal local), SAPI o texto, con síntesis asíncrona (`crates/rb-audio/src/voice.rs:1-30`,
  `:184`, `:371`). El relato se genera como líneas de texto
  (`crates/rb-audio/src/commentary.rs`) y con contexto táctico/estadístico
  (`crates/rb-audio/src/narrative.rs`).

### 6.4 UI (`rb-ui` + frontends en `rb-app`)

- **Máquina de estados.** `AppState` + `Screen` (55 pantallas) + `Mode`
  (`crates/rb-ui/src/screen.rs:39-109`, `:567`), resuelta en `activate`
  (`:2063`).
- **Contrato de vista.** `ScreenView` (`crates/rb-ui/src/view.rs:21`) permite
  dos frontends: consola (`crates/rb-app/src/console.rs:11`) y ventana
  (`crates/rb-app/src/window_ui.rs`).
- **Modos offline**: amistoso, competición, carrera de técnico, ser leyenda,
  entrenamiento, editor y ajustes/guardado
  (`crates/rb-ui/src/screen.rs:39-49`).
- **Pantallas de estrategia**: Game Plan, formación con 3 contextos,
  alineaciones y previa del partido (sección 3.7).

### 6.5 Datos (`rb-data`)

- **`World` como fuente de verdad** (`crates/rb-data/src/world.rs:42-52`):
  equipos, jugadores, competiciones, ajustes, física e ids.
- **Formaciones con contextos**: `Formation` guarda la base en `slots` y las
  variantes "con pelota"/"sin pelota" en `FormationContexts`; una variante
  vacía significa "usar la base" (`crates/rb-data/src/formation.rs:1-10`,
  `:93-117`; `crates/rb-data/src/model.rs:377-389`).
- **Estadio**: capacidad, gradas, asientos, techo, iluminación, césped,
  instalaciones, estado, mejoras por nivel, recaudación, mantenimiento y factor
  de hinchada (`crates/rb-data/src/stadium.rs:1-20`, `:262`, `:649`).
- **Carrera**: el estado de carrera (contratos, mercado, premios, legend)
  vive en `rb-ui`, no en el mundo, para no contaminar el editor
  (`crates/rb-ui/src/contracts.rs:1-20`; `crates/rb-ui/src/career.rs`).
- **Persistencia**: JSON legible por `World::save` / `World::load`
  (`crates/rb-data/src/world.rs`), guardados en `saves/`
  (`crates/rb-ui/src/save.rs`), temporadas en JSON
  (`crates/rb-comp/src/season.rs:987-1031`) y preferencias de pantalla/audio en
  archivos propios (`crates/rb-app/src/display.rs`, `crates/rb-audio/src/settings.rs`).

---

## 7. Verificación

- `cargo check --workspace --offline` en `rustball/`: **OK** (los 8 crates
  compilan; salida con warnings de imports sin usar y una asignación sin usar,
  sin errores).
- Enlaces relativos de este documento y de [PARTIDO.md](PARTIDO.md)
  verificados contra el árbol de archivos (no hay enlaces a archivos
  inexistentes).
- El detalle del partido se contrastó con `crates/rb-sim/src/engine.rs`
  (structs, enums, API pública y bucle principal), `rules.rs`, `discipline.rs`,
  `player.rs`, `ball.rs`, `input.rs`, `coach.rs` y `tactics.rs`.

---

## 8. Desconocidos y límites de este documento

- **No se auditó línea por línea** el motor completo (más de 20 000 líneas en
  `engine.rs`): la descripción es a nivel de módulos, tipos, API pública y
  bucle principal. El comportamiento fino de funciones internas gigantes
  (`compute_target`, `owner_decision`, `move_players`) está documentado por sus
  comentarios y por los tests del propio archivo, no por una lectura completa.
- **Uso real de todas las dependencias declaradas**: `glam` figura en
  `crates/rb-render/Cargo.toml` sin usos en `src/` ni en `examples/`; `winit` y
  `softbuffer` sí se usan, en el backend de ventana de Linux
  (`crates/rb-render/src/window.rs:1409-1430`). Si algún build o feature usa
  `glam`, no se pudo determinar.
- **Comentarios desactualizados**: `crates/rb-render/src/lib.rs:3-5` dice que el
  render no usa crates externos, pero `gpu.rs` usa `wgpu`; este documento sigue
  al código, no al comentario.
- **Rendimiento GPU vs software en partido completo**: pendiente según
  `STATUS.md` (§ Pendientes conocidos); no hay medición en este documento.
- **Contenido exacto del mundo de ejemplo**: cambia con los generadores; los
  números citados en README/STATUS corresponden a la última ejecución de
  `cargo run -p rb-app -- demo`, no se re-ejecutó acá.
