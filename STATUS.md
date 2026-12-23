# Rustball · Estado del proyecto

Resumen verificable del juego de fútbol en Rust con contenido propio.
Última verificación completa: **22/12/2026**, corrida entera en este árbol. Los
números de abajo salen de esa corrida; para refrescarlos, correr el comando que
acompaña a cada número.

## Verificación

| Comprobación | Resultado |
|---|---|
| `cargo test --workspace --offline -- --list` | **2.938 tests** listados · 22/12/2026 |
| `cargo test --workspace --release --offline` | **OK**: la suite completa también pasa en release (sin aserciones de debug ni chequeo de overflow) · 20/12/2026 |
| `cargo run -p rb-app --offline -- demo` | `Temporada 2026 · 938 equipos · 28140 jugadores · 88 competiciones` · Validación: OK · 21/12/2026 |
| `cargo run -p rb-app --offline -- snapshot target\shots_final` | **239 capturas BMP** en la raíz (menú, remapeo de botones del joystick, partido, HUD, tácticas, playbook, pelota parada, festejo, resumen con sus 5 pestañas, 13 cámaras y 3D) más una secuencia de 40 cuadros en `motion/` · 21/12/2026 |

La suite completa se corre con `cargo test --workspace --offline`.

### Tests por crate

| crate | tests listados (22/12/2026, de `cargo test --workspace --offline -- --list`) |
|---|---|
| `rb-core` | 25 |
| `rb-data` | 232 |
| `rb-comp` | 137 |
| `rb-sim` | 824 |
| `rb-render` | 400 |
| `rb-audio` | 321 |
| `rb-ui` | 517 |
| `rb-app` | 482 |
| **total** | **2.938** |

## Crates (8)

| crate | contenido |
|---|---|
| `rb-core` | matemática 2D, RNG determinista, JSON y fechas propios, clima |
| `rb-data` | modelo editable, persistencia, formaciones de 3 contextos, estadios, importadores, pirámide, selecciones (convocatoria y ciclo internacional), agentes libres y presets |
| `rb-comp` | fixtures, tablas, llaves, temporada completa, formatos personalizados, draft, series, escalera, torneo local y clasificación internacional |
| `rb-sim` | motor de partido: física, IA, reglas, set pieces, playbook, tanda, entrenamiento/academia, Game Plan, habilidades y moral de equipo; fútbol reducido 4v4 |
| `rb-render` | framebuffer, cancha/estadio, sprites, HUD moderno, escudos, clima, post-proceso, ventana nativa (Win32 en Windows; `winit` + `softbuffer` en Linux), presentación GPU y gamepad (XInput en Windows; evdev en Linux) |
| `rb-audio` | síntesis, mezcla, ambiente de clima/tribuna, relato y salida de audio (waveOut en Windows; ALSA por `dlopen` en Linux) |
| `rb-ui` | pantallas, modos offline, editor, carrera (club y selección), leyenda, multijugador local, torneo local, academia, escenarios, reglas party y perfil |
| `rb-app` | bucle de juego en ventana, CLI, consola interactiva, LOD humano y animación en capas |

## Capacidades

- **Modos offline**: amistoso (con reglas party), competición con progreso
  guardado, torneo local de 2 a 4 humanos, carrera de técnico, ser leyenda,
  entrenamiento jugable, academia con medallas y estrellas, escenarios de
  práctica, y editor completo (equipos, jugadores, competiciones, reglas,
  formaciones).
- **Modos de competición**: además de temporada y formatos personalizados, el
  motor resuelve draft, series al mejor de X y escalera por divisiones.
- **Multijugador local de 1 a 4 humanos** (`MAX_HUMAN_SLOTS = 4`): cinco modos
  (1P vs PC, 1v1, co-op, 2v1 y 2v2) con dos bloques de teclado y dos gamepads.
  También hay **fútbol reducido 4v4** (rush) con cancha escalada, sin offside e
  IA propia.
- **Perfil local**: medallas por actividad (bronce/plata/oro), récords y
  estadísticas acumuladas, guardado en `saves/profile.json`.
- **Reglas party**: serie al mejor de 1/3/5/7, sorteo de equipos, sin offside,
  faltas o tarjetas opcionales, primero a N goles, gol de oro y preset de balón.
- **Escenarios y academia**: 10 escenarios del catálogo con objetivos y
  estrellas (más escenarios pegados por código compartible) y sesiones de
  academia con dificultad, duración y medalla.
- **Carrera profunda**: decisiones semanales, charla al plantel, cuerpo técnico
  con bonificaciones, confianza de la dirigencia, **entrenamiento individual
  por jugador** (foco, habilidad, intensidad y cupos), cantera con desarrollo y
  retiro, y **mercado con agentes libres operados por la IA** (fichajes por
  necesidad y presupuesto, liberaciones y noticias).
- **Selecciones nacionales**: convocatoria de hasta 23 jugadores, ciclo
  internacional de 4 años (Mundial/continentales/eliminatorias), cupos por
  confederación, amistosos internacionales y pantalla propia en carrera con
  historial y poda de alineaciones. La propuesta completa quedó implementada
  (ver [docs/PROPUESTA_SELECCIONES_Y_LIBRES.md](docs/PROPUESTA_SELECCIONES_Y_LIBRES.md),
  marcada como histórica).
- **Formaciones con 3 contextos** (`FormationContext::ALL`): inicio, con pelota y
  sin pelota, editables por separado y validadas.
- **Posiciones secundarias**: rendimiento pleno en el puesto natural y reducido
  por afinidad en los alternativos declarados.
- **Playbook de pelota parada**: biblioteca de hasta cinco jugadas por equipo,
  asignación por tipo de jugada, zona y botón, cambio de ejecutor en la ventana
  de decisión, y transición de salida con histéresis y tope de tiempo.
- **Cambios y convocatoria configurables**: cambios, ventanas, banco, convocados,
  ventanas extra en alargue y cambios de emergencia.
- **Habilidades de jugador con efecto real**: pase incisivo, tiro colocado,
  trivela, anticipación, primer toque, marcaje, cabezazo, velocidad, físico,
  líder, especialista en penales y reflejos de arquero.
- **Moral de equipo**: sube y baja con los eventos del partido, decae con el
  reloj, se resetea a medias en el entretiempo y afecta decisiones acotadas.
- **Estrategia avanzada**: Game Plan con instrucciones de equipo (10 campos),
  órdenes por jugador (rol, deberes, funciones en pelota parada) y 5 presets.
- **Ciclo de vida del plantel**: desarrollo por edad con pico 24-28, retiro
  progresivo con edad límite y cantera anual que repone los lugares.
- **Reglas de juego (IFAB)**: offside, faltas, tarjetas, expulsiones con
  reacomodo, penales y tanda interactiva, manos (Ley 12), DOGSO, SPA, fuerza
  excesiva, ley de la ventaja, lesiones, alargue y descuento.
- **Lesiones persistentes**: el parte médico del partido jugado se registra en
  la carrera (el jugador queda fuera de las fechas siguientes hasta cumplir la
  baja) y en los torneos multi-partido (libro por equipo humano, descontado
  partido a partido). La alineación excluye a los no disponibles y el amistoso
  no deja consecuencias: descarta el parte y corre con riesgo reducido.
- **Equipaciones**: por equipo con patrón de camiseta, color secundario,
  equipación de arquero y alternativa; resolución de choque entre equipos y
  árbitro manual desde la pantalla de equipaciones.
- **Presentación**: HUD híbrido por widgets (cursor, anillo de dirección con
  potencia, radar translúcido, tarjetas y panel de datos con estadísticas,
  fatiga y momentum), 13 cámaras, animación en capas, repeticiones, intro y
  resumen con MVP, festejos por situación con seis animaciones, vibración del
  gamepad, post-proceso en shaders (GPU y software), bloom en GPU, red 3D
  reactiva, tribunas de fondo y LOD humano con expresiones.
- **Pantalla completa con resolución**: `F10` abre el menú de resoluciones del
  monitor, `F11`/`Alt+Enter` alterna; arranca en fullscreen 720p y se guarda en
  `saves/display.json`.
- **Audio y voz**: sonidos y música sintetizados; relato contextual con Piper TTS
  en español rioplatense (`es_AR-daniela-high`), SAPI o texto de fallback, con
  síntesis asíncrona que no bloquea el hilo del juego.
- **Estadios con economía**: 6 tipos de mejora hasta nivel 10, capacidad
  500–80.000, recaudación por partido, mantenimiento anual y factor de hinchada.
- **Datos**: contenido por defecto 100% propio (`World::sample`), mundo JSON
  editable e importadores opcionales aportados por el usuario.

## Contenido del mundo de ejemplo

`Temporada 2026 · 938 equipos · 28140 jugadores · 88 competiciones`, con
validación OK, según `cargo run -p rb-app -- demo`.

## Pendientes conocidos

- Medición GPU vs software en partido completo: hay una medición headless
  reproducible (`cargo run -p rb-app --example gpu_vs_software --offline`,
  1280x720, Intel Iris Xe): post-proceso 5.9 ms CPU vs 9.6 ms GPU y mallas 3D
  0.24 ms vs 6.0 ms; los números GPU incluyen subida y lectura de vuelta (piso
  de transferencia 8.75 ms), así que son cotas superiores. Falta medir el camino
  real en ventana (sin lectura de vuelta) y con vsync.
- Balance fino y rendimiento en release.
- Port a Linux implementado (ver [docs/PORT_LINUX.md](docs/PORT_LINUX.md)):
  ventana con `winit` + `softbuffer` (`crates/rb-render/src/window.rs:1405-1430`),
  surface GPU con handles nativos de winit (`crates/rb-render/src/gpu.rs:1213`),
  gamepad por evdev (`crates/rb-render/src/gamepad.rs:845`) y audio ALSA cargado
  con `dlopen` (`crates/rb-audio/src/backend.rs:205-411`). Pendientes del port:
  vibración por force-feedback en Linux (hoy `set_gamepad_vibration_slot`
  devuelve `false`, `crates/rb-render/src/gamepad.rs:536-546`), probar con un
  mando físico y en Wayland, y agregar `$XDG_DATA_HOME`/`~/.local/share/rustball/tts`
  a la búsqueda de Piper.
- Los PNG de `docs/media/` se regeneraron el 22/12/2026 desde el snapshot actual
  (mundo de 938 equipos / 88 competiciones). Los GIF (`demo.gif` y `social/`)
  siguen siendo clips de una captura anterior. Se regeneran con
  `cargo run -p rb-app --offline -- snapshot target\shots_final` y la conversión
  de esos BMP a PNG/GIF con Pillow (ver [docs/media/README.md](docs/media/README.md)).
- Más contenido de ligas y competiciones con datos propios o abiertos.

## Cómo ejecutar

```powershell
cd rustball
cargo test --workspace --offline   # suite completa
cargo run -p rb-app -- play       # juego en ventana (menús, editor, partidos)
cargo run -p rb-app -- sim 42     # partido detallado en consola
cargo run -p rb-app -- season     # liga completa simulada
cargo run -p rb-app -- snapshot target\shots_final   # capturas de QA visual
```
