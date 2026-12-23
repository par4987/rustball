# Auditoría de consistencia y armonía arquitectónica · Rustball

- **Fecha:** 19/12/2026
- **Commit analizado (HEAD):** `786e92e` — *Gamepads: sondeo de las 4 ranuras XInput, sin cachear el negativo, 3 versiones de DLL y asignacion por jugador*
- **Alcance:** auditoría de **sólo lectura** del workspace Rust completo: 8 crates (`rb-core`, `rb-data`, `rb-comp`, `rb-sim`, `rb-render`, `rb-audio`, `rb-ui`, `rb-app`), ~220.565 líneas Rust. No se modificó código, no se ejecutó `cargo build/test/check` (otros agentes compilaban en el mismo árbol) ni comandos git que cambien estado.
- **Sobre las referencias de línea:** corresponden al *working copy* en el momento de la lectura (19/12/2026). Había archivos modificados sin commitear por otros dos agentes; se revisaron sus diffs y las regiones citadas no dependen de esos cambios salvo desplazamientos menores. El nombre del módulo o de la función citada al lado es la referencia estable.
- **Nota sobre §7.1 y §7.2:** las líneas citadas de `docs/ARQUITECTURA.md` y `STATUS.md` son las del estado auditado, *antes* de aplicar las correcciones de desincronización en esos mismos documentos (hechas el 19/12/2026). El texto citado sigue siendo identificable aunque el número haya corrido.

---

## Veredicto general

- **La estructura de crates es sólida**: el grafo de dependencias no tiene ciclos y los límites declarados en `DESIGN.md:28-40` se respetan, con la única excepción conocida y documentada de `rb-ui → rb-sim` (`docs/ARQUITECTURA.md:77-83`).
- **El problema real no está en los crates sino en las fronteras**: como `rb-render`, `rb-audio` y `rb-sim` no pueden compartir tipos con `rb-ui`, los mismos conceptos de dominio (kits/color, reloj, geometría de cancha, contexto de formación, acciones de pelota parada, lesiones, medallas) están definidos dos o tres veces, con capas de conversión que se mantienen a mano.
- **Hay un patrón repetido de "espejo + override":** el motor recalcula lo que la UI ya resolvió y la app pisa el resultado en tiempo de ejecución (`sync_referee_kits`). Funciona hoy, pero no hay test que garantice que los dos cálculos coincidan mañana.
- **Hay funcionalidad que se edita pero no llega al motor** (los tres contextos de formación) y funcionalidad del motor que la app ignora (el sistema de lesiones de `rb-sim`). Son los dos huecos más caros que encontré.
- **Recursos y errores están sanos**: caches acotadas (voz LRU 64, historial de repetición 240), `thread_local` confinado a la capa de plataforma, y los 278 `unwrap/expect` de `engine.rs` están todos después de la línea 13655 (módulo de tests). No hay `static mut` ni estado global mutable compartido.
- **La documentación de arquitectura se desincronizó**: conteos de módulos y pantallas, número de submódulos del motor y el estado de `winit` ya no coinciden con el código.

---

## 1. Estructura y fronteras

### 1.1 La geometría de la cancha vive en dos lugares y la cancha reducida no llega a la presentación · ALTA · CONFIRMADO
- **Evidencia:** `rb-sim/src/geometry.rs:11-13` define `PITCH_LENGTH=105`, `PITCH_WIDTH=68`, `GOAL_WIDTH=7.32`; `rb-render/src/pitch.rs:20-22` los redefine igual, y `pitch.rs:1669` repite el ancho del arco. El motor además escala la cancha para 4v4 (`geometry.rs:66-96`, `format.rs:88-90`: para 4v4 la escala es `sqrt(4/11)` ≈ 0,60 → ~63×41 m), pero la cámara, el radar, el HUD y el estadio de `rb-app`/`rb-render` siguen trabajando con 105×68: `window_ui.rs:31` importa las constantes del motor, `window_ui.rs:19369-19388` (`match_camera`) y `:19330-19331` (`camera_focus`) clampean a 105×68, y `rb-render/src/pitch.rs:1122-1139` dibuja las líneas con las constantes fijas.
- **Qué se superpone:** el amistoso permite elegir formato reducido (`rb-ui/src/screen.rs:3773-3778`, `window_ui.rs:1048` pasa `state.friendly_format` a `play_match`), el motor arranca con `PitchGeometry::for_players(4)` y el render dibuja una cancha reglamentaria: los jugadores quedan agrupados en una esquina del campo dibujado.
- **Por qué importa:** es un partido jugable entero con la presentación desalineada respecto de la simulación (cancha, cámara, radar y arco). Además la duplicación de constantes garantiza que cualquier cambio de medidas quede a medias.
- **Sugerencia:** mover las medidas reglamentarias a `rb-core` (o a un crate de datos compartido) y hacer que `rb-render` reciba la geometría por parámetro (`Camera`, `draw_pitch_field`, radar) en vez de usar constantes. `PitchGeometry` ya existe: sólo falta que cruce la frontera como dato.

### 1.2 Tres representaciones de color y dos de geometría 2D con el mismo nombre · MEDIA · CONFIRMADO
- **Evidencia:** `rb-render/src/color.rs:3-13` (`Color(u32)` con paleta `BLACK..YELLOW`), `rb-ui/src/kits.rs:58-74` (`Rgb{r,g,b}` con otra paleta `WHITE..MAGENTA`) y `rb-sim/src/kits.rs:44-50` (`Rgb{r,g,b}` propio). Se suman `rb-data::TeamColors` (hex string) y `rb-app/match_wire.rs:385-411` con las conversiones `rgb`, `render_color`, `engine_rgb`, `on_pitch_rgb`.
- **Qué se superpone:** el mismo concepto "color de camiseta" tiene 4 tipos y 3 conversiones, con paletas que no coinciden (`rb-render` `GREEN=0x00FF00` vs `rb-ui` `GREEN=(0,170,0)`; `GRAY` es `128,128,128` en ambas, pero el valor por defecto de cada paleta es distinto).
- **Por qué importa:** un color puede verse distinto según qué capa lo elija; ya pasó que el árbitro se resolvía contra colores declarados y no contra los que se ven (por eso existe el override).
- **Sugerencia:** un solo tipo de color de kit en `rb-core` (o `rb-data`) y conversiones únicas hacia `rb_render::Color`. Idem `Rect`: `rb-core/src/math.rs:207` es f32 de mundo y `rb-ui/src/hub.rs:515` es i32 de pantalla; renombrar el de UI (`ScreenRect`) alcanza.

### 1.3 `rb-audio` reimplementa primitivas de `rb-core` · BAJA · CONFIRMADO
- **Evidencia:** `rb-audio/Cargo.toml` no declara dependencias; `rb-audio/src/synth.rs:91` (xorshift32) y `rb-audio/src/narrative.rs:656-658` (`NarrativeRng`, xorshift64*) reimplementan lo que `rb-core/src/rng.rs:9` ya provee. `rb-core` no depende de nada, así que usarlo no violaría la regla de `DESIGN.md:37`.
- **Por qué importa:** dos RNG distintos para el mismo propósito y una copia de la fórmula que puede divergir (la de synth es xorshift32, la de narrative xorshift64*, la de core otra secuencia).
- **Sugerencia:** declarar `rb-core` en `rb-audio` y borrar los RNG locales. Es la única frontera donde el aislamiento total compra menos de lo que cuesta.

### 1.4 Colisiones de nombre entre crates para conceptos distintos · BAJA · CONFIRMADO
- **Evidencia:** `MatchPhase` = fase de competición en `rb-comp/src/season.rs:50` vs. fase de partido en `rb-sim/src/engine.rs:618`; `CardKind` = tarjeta arbitral en `rb-sim/src/events.rs:118` y en `rb-render/src/presentation.rs:191` vs. tipo de tarjeta de menú en `rb-ui/src/hub.rs:15`; `Difficulty` = 6 niveles de partido en `rb-data/src/model.rs:1227` vs. 3 de academia en `rb-sim/src/training.rs:97`; `ControlProfile` = PES/Clásico en `rb-app/src/controls.rs:569` vs. Teclado/Gamepad/Mixto en `rb-ui/src/main_menu.rs:64`; `KitPattern` en `rb-data/src/kit.rs:26` vs. `rb-app/src/player_model.rs:80`; `MAX_GAMEPADS` = 4 ranuras XInput en `rb-render/src/gamepad.rs:32` vs. 2 jugadores con mando en `rb-ui/src/multiplayer.rs:16` (que a la vez declara `GAMEPAD_SLOTS = 4`).
- **Por qué importa:** no es cosmético: al leer un `match` o un import, el mismo nombre puede ser dos cosas incompatibles, y `MAX_GAMEPADS` vale 4 o 2 según el crate.
- **Sugerencia:** renombrar por dominio (`CompetitionPhase`, `MenuCardKind`, `AcademyDifficulty`, `PadSlotCount`).

---

## 2. Fuente única de la verdad

### 2.1 Resolución de kits duplicada: `rb-sim` es espejo de `rb-ui` · ALTA · CONFIRMADO
- **Evidencia:** `rb-sim/src/kits.rs:1-40` lo declara explícitamente ("rb-sim no depende de rb-ui, así que acá vive la lógica equivalente a `rb_ui::select_match_kits`") y `:464` ("espejo determinista y acotado"). La versión real es `rb-ui/src/kits.rs:533-543` (`select_match_kits`). La app sincroniza a mano con `rb-app/src/match_wire.rs:424-429` (`sync_referee_kits` → `engine.set_on_pitch_kit_colors`), y el motor arranca con su propio cálculo en `rb-sim/src/engine.rs:1219`.
- **Qué se superpone:** dos resolutores del mismo problema (elegir 4 camisetas sin choque) con la misma métrica ΔE00 implementada dos veces (`rb-sim/src/kits.rs:125`, `rb-ui/src/kits.rs:227` y `:292`), más un tercer cálculo de distancia en `rb-app/src/match_wire.rs:390`.
- **Por qué importa:** si uno cambia el umbral (`CLASH_THRESHOLD = 30`, `rb-ui/src/kits.rs:31`) o el algoritmo de alternativas, el árbitro se elige contra un conjunto de colores distinto del que se ve. El override lo tapa sólo cuando la app lo llama; un partido headless o una ruta nueva no lo hace. No hay ningún test que compare ambos resolutores.
- **Sugerencia:** una sola implementación en un crate base (`rb-core`/`rb-data`) que usen `rb-ui` y `rb-sim`, y borrar el espejo. Mientras tanto, un test de paridad en `rb-app` que compare `select_match_kits` con `match_kit_colors` sobre equipos del mundo.

### 2.2 Duración de mitades y reloj: tres implementaciones que no coinciden · ALTA · CONFIRMADO
- **Evidencia:** el motor calcula `half_seconds = match_minutes/2` y `half_end` con alargue de 15' (`rb-sim/src/engine.rs:2749-2761`); el HUD de la app lo recalcula con las mismas reglas pero por su cuenta (`rb-app/src/hud_rules.rs:47-53`, `:97-112`); y `rb-render/src/pitch.rs:3196-3204` (`half_bounds_minutes`) **hardcodea 45/90/105/120**. Ese último alimenta `format_match_minute` (`pitch.rs:3225-3233`), `half_progress` (`:3237-3241`) y `draw_hud` (`rb-render/src/hud.rs:402,438,486`).
- **Qué se superpone:** el mismo reloj del partido con tres fuentes. `half_minutes` es configurable por el usuario (`rb-data/src/model.rs:1262`, `rb-ui/src/settings.rs:129`, aplicado en `window_ui.rs:1034` y `rb-ui/src/screen.rs:3810`), pero la presentación asume 45'.
- **Por qué importa:** con mitades de, digamos, 5 minutos, el HUD muestra `45'` al empezar el segundo tiempo y la barra de progreso avanza 5/45. El test `hud_rules.rs:1025-1048` consagra el supuesto de 45' (`engine.clock.elapsed = 45*60 + ...`).
- **Sugerencia:** que el motor exponga las duraciones efectivas (`half_seconds`, `half_start`) y que HUD/repetición/resumen las consulten. `half_bounds_minutes` debería recibir la duración, no adivinarla.

### 2.3 Los tres contextos de formación se editan y se muestran, pero el motor sólo usa la base · ALTA · CONFIRMADO (la consecuencia de diseño es SOSPECHA)
- **Evidencia:** `rb-data/src/formation.rs:25-63` define `FormationContext {Kickoff, WithBall, WithoutBall}` y `Formation.contexts` (`model.rs:426`); `rb-sim/src/player.rs:410-415` (`formation_base`) lee `self.formation.slots` y nada más; una búsqueda de `contexts` en todo `rb-sim/src` no encuentra lectura de los contextos de `rb-data` (sólo el `ContextState` propio de `offball.rs:480`, que es un estado de IA sin balón, no un cambio de alineación). `rb-sim/src/offball.rs:447` define **otro** enum `FormationContext {Kickoff, Attack, Defence}`. La app los muestra y edita (`window_ui.rs:8356`, `:8445`, editor en `rb-ui/src/formation_editor.rs`).
- **Qué se superpone:** dos enums con el mismo nombre y los mismos tres estados, y tres contextos editables que no cambian la formación del partido.
- **Por qué importa:** el usuario edita "con pelota/sin pelota" y el motor juega siempre con la base. `STATUS.md:74-75` los presenta como característica ("editables por separado y validadas") sin aclarar que no se aplican, lo que genera expectativa falsa.
- **Sugerencia:** decidir: (a) que el motor aplique `formation.context_slots(ctx)` según su `ContextState`, mapeando los dos enums a uno; o (b) declarar los contextos como dato de editor/visualización y no como alineación de partido. Cualquiera de las dos es mejor que el estado actual.

### 2.4 Dos sistemas de lesiones: el del motor quedó sin usar · MEDIA-ALTA · CONFIRMADO
- **Evidencia:** `rb-sim/src/injury.rs:24` (`InjuryKind {Minor, Serious}`) con `InjuryList` (`:145`) y API en el motor (`engine.rs:1458-1491`, `set_injury_list`, `post_match_injury_list`). No hay ningún llamador fuera de `rb-sim`: la búsqueda de `InjuryList|set_injury_list|post_match_injury` sólo devuelve líneas de `rb-sim`. La carrera usa otro modelo: `rb-ui/src/contracts.rs:263-289` (`InjuryKind {Knock, Muscle, Ligament, Fracture}`, `Injury {kind, matches_out}`) generado al azar en `contracts.rs:318-324` y usado en `rb-ui/src/career.rs:4590`.
- **Qué se superpone:** dos enums de lesión incompatibles y dos ciclos de vida. El parte médico real del partido (`rb-sim`) no llega a la carrera; la carrera inventa lesiones por su cuenta.
- **Por qué importa:** una lesión grave ocurrida en cancha no persiste, y una lesión de carrera no tiene relación con lo que pasó en el partido. Es la definición de dos fuentes de verdad.
- **Sugerencia:** que la carrera consuma `engine.post_match_injury_list()` y traduzca `InjuryKind` del motor a la severidad que muestra la UI; o borrar `InjuryList` si se decidió que es responsabilidad exclusiva de `rb-ui`.

### 2.5 Dos entrenamientos y dos academias con enums divergentes · MEDIA · CONFIRMADO
- **Evidencia:** `rb-ui/src/training.rs:8-24` define `TrainingDrill` (6 variantes) y `TrainingSession` con resolución por RNG puro; `rb-sim/src/training.rs:29-55` define otro `TrainingDrill` (9 variantes, incluye `Penalty`, `FinishingPressure`, `FreeArena`) y `TrainingAcademy` con física real. La pantalla `TrainingSession` de `rb-ui` usa el primero (`rb-ui/src/screen.rs:38, 2036`); la academia `rb-ui/src/academy.rs:13` usa el segundo. También hay dos `Difficulty` (§1.4) y dos `Medal` (`rb-sim/src/training.rs:167` vs. `rb-ui/src/profile.rs:74`, convertidos en `rb-ui/src/academy.rs:212` con `profile_medal`).
- **Por qué importa:** el jugador tiene dos experiencias de entrenamiento con la misma etiqueta y distinto modelo; agregar un drill obliga a tocar dos enums y dos pantallas, y los nombres no coinciden.
- **Sugerencia:** unificar en `rb-sim` el catálogo de drills y hacer que el modo simple de `rb-ui` sea una variante sin física del mismo enum; una sola `Medal` (la de `rb-sim`, reexportada por `rb-ui`).

### 2.6 Pelota parada: la app re-deriva lo que el motor ya calcula · MEDIA · CONFIRMADO
- **Evidencia:** el motor define `SetPieceAction` con 7 variantes (`rb-sim/src/setpiece.rs:23-38`) y `SetPieceOption` con disponibilidad, recomendación, potencia y mira (`:86-104`); la app define **su** `SetPieceAction` de 2 variantes (`rb-app/src/setpiece_ui.rs:49-54`), **su** `SetPieceOption` (`:58-66`), **su** `SetPieceLayout`/`SetPieceHit` (`:776-803`) y rearma las opciones por `RestartKind` a mano (`options_for`, `:546-610`), ignorando `engine.set_piece_options()` salvo para la franja de acciones (`engine_actions`, `:130`). Además `aim_target` (`:628-675`) reimplementa la geometría del motor: sólo coincide literalmente con `engine.rs:5612` (lateral `12 + power*18`) y `:5641` (saque de arco `35 + power*35`); tiro libre, córner y penal son aproximaciones propias.
- **Qué se superpone:** dos catálogos de acciones para la misma jugada, dos layouts, dos enums de hit y una geometría de mira duplicada con un comentario (`:627`) que afirma "según la geometría que usa el motor" y no siempre es cierto.
- **Por qué importa:** el panel puede ofrecer/deshabilitar algo distinto de lo que el motor acepta; la mira puede apuntar a otro lado que el destino real del remate.
- **Sugerencia:** que la app dibuje directamente `rb_sim::SetPieceOption` (agregándole lo visual que falte) y que `aim_target` se mueva a `rb-sim` como función pura usada por motor y HUD. El `SetPieceLayout` de `rb-ui/src/setpiece.rs:320` está hoy exportado pero no lo usa nadie fuera de `rb-ui`: borrarlo o unificarlo con el de la app.

### 2.7 El relato calcula la precisión de pase distinto que el resumen · MEDIA · CONFIRMADO
- **Evidencia:** `rb-app/src/match_wire.rs:1222-1225` arma el contexto del relato con `passes_completed = [stats.receptions[0].min(stats.passes[0]), ...]`; el motor calcula la precisión real con `stats.passes_completed` (`rb-sim/src/engine.rs:552-563`), que es lo que muestran la pausa (`rb-app/src/match_data.rs:136-138`) y el resumen (`window_ui.rs:15653-15668`).
- **Por qué importa:** el relator puede decir "80% de precisión" mientras el resumen dice "70%" en el mismo partido, porque "recepción" no es "pase completado" (una recepción puede ser de un despeje rival o de un pase no contado).
- **Sugerencia:** `passes_completed: stats.passes_completed`. Si la intención era no contar pases sin receptor identificado, que el motor exponga esa métrica con su propio nombre.

### 2.8 Configuración repartida entre `GameSettings` y `DisplayConfig` (y audio duplicado) · MEDIA · CONFIRMADO
- **Evidencia:** `rb-data/src/model.rs:1258-1270` (`GameSettings.fullscreen, resolution_width/height, sound_enabled, music_enabled`) y `rb-app/src/display.rs:39-54` (`DisplayConfig.fullscreen, width, height, ...`) con conversión en `display.rs:151-153`. Al arrancar se aplican ambos: `window_ui.rs:120` carga `DisplayConfig`, `:110-111` lee `world.settings.sound_enabled/music_enabled`, `:152` mutea según eso y `:155-156` aplica después `AudioConfig` (volúmenes/mutes por bus del `audio.cfg`). `half_minutes` sólo se usa en el amistoso (`window_ui.rs:1034`, `rb-ui/src/screen.rs:3810`); competición y carrera pasan `CompetitionRules` (`window_ui.rs:992`, `:19796`), cuyo `match_minutes` es 90 por defecto (`rb-data/src/model.rs:945`).
- **Qué se superpone:** tres fuentes para "cómo se ve y suena el juego" (mundo guardado, `display.json`, `audio.cfg`), con orden de aplicación que puede contradecir: el mute del mundo se puede pisar con el `AudioConfig`, y `fullscreen` del mundo queda obsoleto porque sólo se actualiza `display.json` (`window_ui.rs:568-571`).
- **Por qué importa:** el ajuste que el usuario cambia en una pantalla puede no ser el que manda; y "minutos por tiempo" parece global pero no aplica fuera del amistoso.
- **Sugerencia:** elegir un dueño por ajuste: presentación y audio en `DisplayConfig`/`AudioConfig` (y borrar los campos de `GameSettings`), duración de partido en `CompetitionRules` con el valor del mundo como default, o sincronizar explícitamente en ambos sentidos con un test.

### 2.9 El editor redefine `Position::ALL` · BAJA · CONFIRMADO
- **Evidencia:** `rb-ui/src/editor.rs:12` declara `POSITIONS: [Position; 13]` con las mismas 13 posiciones que `rb-data/src/model.rs:64` (`Position::ALL`). Todos los demás consumidores usan `Position::ALL` (`rb-data/src/positions.rs:225`, `rb-data/src/sample.rs:1166`, `rb-ui/src/formation_editor.rs:455`, etc.).
- **Por qué importa:** agregar una posición a `ALL` no actualiza el editor; el orden puede divergir en silencio.
- **Sugerencia:** `pub const POSITIONS: [Position; 13] = Position::ALL;` o directamente eliminar el alias.

---

## 3. UI y presentación

### 3.1 Dos HUD implementados en paralelo; el clásico sólo se usa en repeticiones · MEDIA · CONFIRMADO
- **Evidencia:** `rb-render/src/hud.rs` (HUD por widgets) y `rb-render/src/hud_modern.rs` (HUD híbrido con radar/estela). El partido en vivo dibuja sólo el moderno (`rb-app/src/window_ui.rs:16617`), mientras que la repetición dibuja el clásico (`window_ui.rs:14788`). No hay ajuste para elegir estilo: `hud_style`/`HudStyle` no existen en el código.
- **Por qué importa:** la repetición muestra un HUD distinto del partido (mismo estado, dos dibujos), y cualquier indicador nuevo hay que agregarlo dos veces o queda sólo en uno. Los snapshots de QA (`window_ui.rs:4022-4201`) comparan rendimiento entre ambos, lo que confirma que son alternativas, no capas.
- **Sugerencia:** consolidar en un HUD con estilos (clásico/moderno) o eliminar el clásico y usar el moderno también en repetición.

### 3.2 Mapeo de teclas duplicado en dos ramas del bucle de partido · BAJA-MEDIA · CONFIRMADO
- **Evidencia:** `rb-app/src/window_ui.rs:12571-12595` (rama pelota parada) y `:12598-12634` (rama normal) repiten casi literalmente los mismos `match key` para `Escape`, `M`, `C` y `P`, con la misma lógica de pausa, mute, cambio de cámara y cambio de perfil.
- **Por qué importa:** una tecla nueva o un cambio de comportamiento hay que hacerlo dos veces; la divergencia ya es sutil (la rama de pelota parada limpia `shoot_hold` e `input_buffer`, la otra también, pero el orden y los banners difieren).
- **Sugerencia:** extraer `handle_global_match_key(key, ...) -> bool` y llamarlo desde ambas ramas.

### 3.3 `window_ui.rs` como monolito de integración · MEDIA · CONFIRMADO
- **Evidencia:** `crates/rb-app/src/window_ui.rs` tiene 25.117 líneas (11% del workspace): bucle de menú, bucle de partido, render de todas las pantallas genéricas, pantallas bespoke (amistoso, controles, picker), editor de equipaciones, pausa, playbook, formación, alineación, entrenamiento, resumen, penales, repeticiones, festejo, snapshots de QA y sus tests. Sólo 4 pantallas tienen renderer propio en `render_screen` (`window_ui.rs:5471-5493`); el resto cae en `render_generic_screen`.
- **Por qué importa:** es el punto único de acoplamiento de todo el juego; además el reparto desparejo (unas pantallas bespoke y otras genéricas) hace que la experiencia y las capacidades (mouse, atajos, héroes) varíen de pantalla en pantalla sin un criterio declarado.
- **Sugerencia:** partir en `menu_ui`, `match_ui`, `match_pause`, `snapshot` y `screens/*`; y decidir el criterio de qué pantallas merecen renderer propio.

### 3.4 Capas acumulables en el HUD del partido · BAJA · SOSPECHA (no verifiqué solapamientos gráficos exactos)
- **Evidencia:** en un mismo frame se dibujan banner de evento, feed, badge de voz, barra de momentos, cartel de reinicio, subtítulos, barras de potencia, transición, resultado de penal, pausa y resumen (`window_ui.rs:13641-13743`). El gating es manual y variable: el banner se saltea si hay cartel de reinicio (`:13662`), los subtítulos se apagan con pausa (`:13686`), pero las barras de potencia sólo miran pausa (`:13696`) y el resultado de penal se dibuja siempre (`:13726-13728`). El `restart_card` se calcula sólo si no hay pausa/festejo/repetición (`:13643-13647`).
- **Por qué importa:** cada capa nueva obliga a recordar agregar su condición en todos los demás lugares; no hay un z-order declarado ni una pila de overlays. Un cambio de orden puede tapar un cartel con otro.
- **Sugerencia:** una pila de overlays con prioridad y una única consulta `can_draw(layer)`, en vez de condiciones `pause.is_none() && celebration.is_none()` repartidas.

---

## 4. Entrada

### 4.1 Dos `ControlProfile` en el mismo binario · BAJA · CONFIRMADO
- **Evidencia:** `rb-app/src/controls.rs:569` (`Classic`/`Pes`, el perfil de mando del partido) y `rb-ui/src/main_menu.rs:64` (`KeyboardMouse`/`Gamepad`/`Mixed`, el perfil de dispositivo del menú). `window_ui.rs` usa ambos en contextos distintos.
- **Por qué importa:** nombres iguales con semánticas disjuntas; un `use` equivocado no da error de tipo hasta que se usa.
- **Sugerencia:** renombrar `MatchControls`/`InputDeviceProfile`.

### 4.2 Mapeos de teclado divergentes entre perfiles · BAJA · SOSPECHA
- **Evidencia:** `rb-app/src/controls.rs` define las mismas acciones para `ControlProfile::Classic` y `::Pes` en varias ramas (`:635-720`, `:732-841`, `:1070-1362`) y además hay mapeos por contexto (`KeyContext::Defending | KeeperRush`, `:779-834`, `:1192-1270`). La tabla del comentario de cabecera (`controls.rs:15-38`) documenta el mapeo PES, pero la cantidad de ramas hace fácil que una tecla quede sólo en una de las dos rutas de procesamiento (tecla suelta vs. combo vs. pad).
- **Por qué importa:** el test `every_action_is_reachable_in_each_profile` (mencionado en la lista de tests) parece cubrir la alcanzabilidad de acciones, pero no que cada tecla de cada contexto haga lo mismo por las tres vías.
- **Sugerencia:** una tabla declarativa de bindings (perfil × contexto × dispositivo → acción) consumida por teclado, combos y pad, en vez de tres `match` paralelos. No encontré una tecla muerta concreta; lo dejo como sospecha estructural.

---

## 5. Datos, estado y recursos

### 5.1 IDs e índices: en general sanos; la convención de equivalencia ID↔índice es implícita · BAJA · SOSPECHA
- **Evidencia:** los IDs son newtypes (`rb-data/src/model.rs`), y hay usos de `.0` para claves de animación (seguro: `player_anim.rs:122`, `window_ui.rs:16049`) pero también construcciones por convención `TeamId(index as u32 + 1)` (`rb-data/src/kit.rs:717`, `rb-data/src/sample.rs:736`, `rb-comp/src/local.rs:1124`) y `PlayerId(900_000 + number)` para jugadores sintéticos (`rb-sim/src/player.rs:764`). `Position::index/from_index` recorta con `min` (`model.rs:88-90`) en vez de fallar.
- **Por qué importa:** la unicidad de IDs depende de que nadie colisione con esos rangos base; no hay un tipo que lo impida ni un test que lo documente.
- **Sugerencia:** centralizar los rangos reservados (constantes con nombre y un test que verifique unicidad), y que `from_index` devuelva `Option` o haga `debug_assert` del rango.

### 5.2 Recursos: sin fugas evidentes · BAJA · CONFIRMADO
- **Evidencia:** las caches globales son acotadas o de un solo entry: `VoiceCache` LRU de 64 (`rb-audio/src/voice.rs:125`), `history` de repetición limitado a 240 (`window_ui.rs:12968`), `model3d` `OnceLock` por malla (`rb-render/src/model3d.rs:339,358,507`), `STADIUM_LAST` de un entry (`rb-render/src/stadium.rs:2802`), `PACK` once (`rb-audio/src/lines.rs:695`). Los `HashMap` de `PoseAnimator`/`RigAnimator` (`player_anim.rs:254`, `player_rig.rs:1211`) viven por partido y se recrean. `thread_local` está confinado a Win32/gamepad/fuente/estadísticas (`rb-render/src/window.rs:659-667`, `gamepad.rs:705-708`, `pitch.rs:1186`, `stadium.rs:2796`) y a preferencias de kits (`rb-app/src/kit_setup.rs:170-172`).
- **Por qué importa:** nada que marcar como grave. El único olor es que la preferencia de kits y el override del árbitro son estado global de proceso (`kit_setup.rs:170`, `window_ui.rs:16074-16080`) en vez de parámetros, lo que hace difícil testear dos contextos a la vez.
- **Sugerencia:** pasar `KitPreferences` explícitamente donde se pueda; dejar el thread_local sólo para la capa Win32 real.

---

## 6. Manejo de errores

### 6.1 Los panics productivos son pocos y en su mayoría invariantes defendibles · BAJA · CONFIRMADO
- **Evidencia:** conté llamadas propensas a panic antes del primer `#[cfg(test)]` de cada archivo: `window_ui.rs` 6, `rb-data/src/sample.rs` 5, `rb-audio/src/lines.rs` 5, el resto por debajo de 5. En `engine.rs` hay 278 `unwrap/expect` pero **todos** después de la línea 13655 (módulo de tests); lo mismo en `career.rs`. Los casos productivos son `expect("carrera activa")`/`expect("leyenda activa")` en `window_ui.rs:852,929,939,967`, `pause.as_mut().unwrap()` (`:12863`) y `replay.take().unwrap()` (`:12945`) — invariantes de flujo que ya están guardados por el `if let`/`else if` de arriba —, los `expect` de datos embebidos en `rb-data/src/sample.rs:263-568` y el `panic!("paquete de relato inválido: {error}")` de `rb-audio/src/lines.rs:697` si el contenido empaquetado no parsea.
- **Por qué importa:** no es un problema de calidad general; el riesgo está concentrado en el contenido embebido y en los invariantes de `AppState`. Los `unsafe` están sólo donde se espera (FFI): `rb-render/window.rs` 16, `rb-audio/backend.rs` 10, `rb-render/gamepad.rs` 6, `rb-render/gpu.rs` 5.
- **Sugerencia:** convertir el parseo del paquete de relato en error recuperable con fallback (el juego ya tiene modo "sin voz/texto"); dejar los `expect` de invariantes con un `debug_assert!` y un mensaje que diga qué pantalla/estado lo rompió.

---

## 7. Deriva y documentación

### 7.1 `docs/ARQUITECTURA.md` ya no describe el árbol · MEDIA · CONFIRMADO
- **Evidencia (doc vs. código):**
  - `:265` "Los 34 módulos" de `rb-ui` → `rb-ui/src/lib.rs` declara **38**.
  - `:287` "Los 19 módulos" de `rb-app` → `rb-app/src/main.rs` declara **20** (incluye `frame_pacer.rs`).
  - `:253` y `:506` "47 pantallas" → `rb-ui/src/screen.rs:80-155` tiene **55** variantes y `ALL_SCREENS` 55 entradas.
  - `:185` "tres submódulos privados" del motor → `rb-sim/src/engine.rs:53-72` declara **cinco** (`actions`, `realism`, `wave6`, `contact_engine`, `scenario`).
  - `:200-205` y `:561-563` "`winit` y `glam` están declarados pero no se usan" → `winit` **sí** se usa en el backend Linux (`rb-render/src/window.rs:1423-1430`); `glam` sigue sin usos (mis coincidencias de "glam" eran la palabra "reglamentario").
- **Por qué importa:** el doc se presenta como "la arquitectura real… cada afirmación respaldada por el código" (`:3-18`); hoy varias afirmaciones son falsas y se usa como contrato en auditorías como ésta.
- **Sugerencia:** regenerar los conteos al cambiar la estructura y quitar números que envejecen (referir al módulo, no a "34 módulos").

### 7.2 `STATUS.md` declara verificaciones que no se pueden re-verificar acá · BAJA · NO VERIFICADO
- **Evidencia:** `STATUS.md:10-12` promete 2.636 tests, el demo del mundo y 195 capturas. No corrí `cargo` (prohibido por la tarea), así que no lo confirmo ni lo niego. El desglose por crate (`:20-28`) es plausible pero depende del árbol de ese día.
- **Sugerencia:** dejar en el doc el comando y la fecha, no sólo el número; o generarlo por CI.

### 7.3 Inventario de TODO/FIXME concentrado en el motor y la presentación · BAJA · CONFIRMADO
- **Evidencia:** 30 marcas en `rb-sim/src/engine.rs`, 16 en `rb-app/src/window_ui.rs`, 15 en `rb-render/src/pitch.rs`, 11 en `rb-render/src/stadium.rs`, 10 en `rb-ui/src/modes.rs`, 8 en `rb-sim/src/offball.rs` y `coach.rs`, 8 en `rb-render/src/post.rs`. El resto disperso.
- **Por qué importa:** no es un error, pero marca dónde el desarrollo dejó costuras; coincide con los archivos más grandes y más parcheados por olas.
- **Sugerencia:** clasificarlos por tema (física, IA, render, GPU) una vez y convertirlos en tareas; hoy no dicen si son deuda activa o notas históricas.

### 7.4 Nombres de módulos por "ola" de desarrollo · BAJA · CONFIRMADO
- **Evidencia:** `rb-sim/src/engine_wave6.rs`, `rb-sim/examples/wave5_report.rs`, `docs/PES_BRECHA_OLA4.md`, `docs/PES_BRECHA_OLA5.md`; el comentario de `engine.rs:59-62` dice "Ajustes de la ola 6 (árbitro, precisión de pases, barridas, apuntado, saque del medio, achique del arquero)".
- **Por qué importa:** el módulo agrupa por *cuándo* se escribió, no por responsabilidad; nadie sabe qué hay dentro sin abrirlo, y el nombre no sobrevive a la siguiente ola.
- **Sugerencia:** renombrar por dominio (`engine_referee`, `engine_aiming`, …) y mover cada bloque a su módulo temático.

### 7.5 API pública muerta o redundante · BAJA · CONFIRMADO
- **Evidencia:** `rb-render/src/pitch.rs:3189` `format_clock` sólo se usa en tests de ese archivo; `rb-ui/src/setpiece.rs:307-357` (`SetPieceHit`, `SetPieceLayout`, `set_piece_layout`) se exportan en `rb-ui/src/lib.rs:175-179` pero ningún otro crate los usa (la app usa los suyos, §2.6); `rb-sim::InjuryList` hacia afuera (§2.4).
- **Sugerencia:** borrar o unificar lo que no tiene consumidor; la API pública de un crate debería tener al menos un usuario fuera de sus tests.

---

## 8. Tests

### 8.1 Invariante crítico sin test: paridad de los dos resolutores de kits · MEDIA · CONFIRMADO
- **Evidencia:** `rb-sim/src/kits.rs:841-868` y `rb-ui/src/kits.rs:872-1126` prueban cada uno por su lado; no existe ningún test que compare ambos resultados (la app sólo sincroniza en runtime, `rb-app/src/match_wire.rs:427`). Tampoco hay test de que `referee_kit_color` cambie cuando cambia el kit fijado a mano.
- **Sugerencia:** test en `rb-app` sobre los 734 equipos del mundo: para cada par, `select_match_kits` y `match_kit_colors` deben coincidir (o documentar por qué no).

### 8.2 Tests que consagran el supuesto de 45 minutos · MEDIA · CONFIRMADO
- **Evidencia:** `rb-app/src/hud_rules.rs:1025-1048` construye el reloj con `45*60` y espera `2T 52'`; `rb-render/src/pitch.rs:4648-4661` testea `format_match_minute`/`half_progress` con la tabla fija 45/90/105/120. Ningún test usa `half_minutes` distinto de 45.
- **Por qué importa:** los tests pasan justamente porque no prueban la configuración real (§2.2).
- **Sugerencia:** agregar casos con mitades cortas (5, 10 minutos) y hacer que los helpers reciban la duración; ahí el test actual va a fallar y mostrará el bug.

### 8.3 Cobertura duplicada del mismo comportamiento entre crates · BAJA · CONFIRMADO
- **Evidencia:** el formato reducido se testea en `rb-sim/src/format.rs:143-164`, `rb-sim/tests/small_sided.rs` y de nuevo en `rb-ui/src/match_mode.rs:508-538`; la geometría escalada en `rb-sim/src/geometry.rs:417-457`. No es dañino, pero infla el conteo de tests y no agrega invariantes nuevos.
- **Sugerencia:** dejar el detalle en `rb-sim` y en `rb-ui` sólo un test de integración que verifique que `simulate_match_with_format` propaga el formato.

---

## Top 10 arreglos (por impacto)

1. **Compartir la geometría de cancha** entre simulación y render (mover medidas a `rb-core`, pasar `PitchGeometry` a cámara/radar/dibujo) y arreglar el 4v4, que hoy se juega en campo chico y se dibuja en campo reglamentario (§1.1).
2. **Una sola fuente del reloj y la duración de mitades** en el motor; HUD, repetición y resumen lo consultan. Eliminar la tabla fija 45/90/105/120 (§2.2, §8.2).
3. **Un solo resolutor de kits** en un crate base y borrar el espejo de `rb-sim`; agregar test de paridad. Mientras no se pueda, al menos test de paridad en `rb-app` (§2.1, §8.1).
4. **Conectar o retirar los contextos de formación**: unificar los dos `FormationContext` y hacer que el motor aplique con pelota/sin pelota, o declararlos dato de editor (§2.3).
5. **Unificar lesiones**: que la carrera consuma `InjuryList` del motor (o borrar el sistema muerto) y quedarse con un solo `InjuryKind` (§2.4).
6. **Unificar el catálogo de entrenamiento**: un `TrainingDrill`, una `Difficulty` y una `Medal` compartidas entre `rb-sim` y `rb-ui` (§2.5).
7. **Consolidar la pelota parada**: la app dibuja `rb_sim::SetPieceOption`, `aim_target` vive en `rb-sim`, y se borra el layout muerto de `rb-ui` (§2.6, §7.5).
8. **Un solo dueño por ajuste**: pantalla/audio en `DisplayConfig`/`AudioConfig` (quitar de `GameSettings` o sincronizar), y aclarar si `half_minutes` es global (§2.8).
9. **Relato y resumen con la misma métrica de pases** (`stats.passes_completed`) (§2.7).
10. **Actualizar `ARQUITECTURA.md`/`STATUS.md`** a los conteos reales y consolidar el HUD (estilo elegible o uno solo) (§7.1, §3.1).

**Estado al 20/12/2026 (posterior al informe):** el 3 (kits), el 4 (contextos de
formación), el 5 (lesiones: `InjuryKind` único en `rb-data`, con las lesiones
del partido conectadas a la carrera y a los torneos multi-partido), el 6
(entrenamiento) y el 9 (métrica de pases del relato) quedaron resueltos en el
árbol; del 10 se actualizaron los conteos de `STATUS.md`, `README.md` y
`ARQUITECTURA.md`, no la consolidación del HUD. El resto sigue pendiente.

**Estado al 23/12/2026:** los conteos de módulos cambiaron desde la auditoría:
`rb-ui` declara **39** módulos (`crates/rb-ui/src/lib.rs:7-45`) y `rb-app`
declara **23** (`crates/rb-app/src/main.rs:3-25`). El mundo de ejemplo tiene
**938 equipos · 28 140 jugadores · 88 competiciones** y la suite lista **2960
tests**. El port a Linux quedó implementado y documentado en `README.md`,
`STATUS.md`, `docs/INDEX.md` y `docs/ARQUITECTURA.md`.

---

**Lo que no pude verificar:** compilación, warnings y suite de tests (la tarea prohíbe `cargo` porque otros dos agentes compilan en el mismo árbol); el número de tests de `STATUS.md`; el resultado visual exacto del 4v4 (lo deduzco de las constantes y del flujo, no de una captura); y no revisé línea por línea los 25k de `window_ui.rs` ni los 23k de `engine.rs`, sino sus interfaces, sus módulos y los puntos de integración.
