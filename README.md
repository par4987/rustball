# Rustball

Juego de fútbol en Rust para Windows y Linux, offline y con contenido propio: motor de
partido, renderer, UI, audio y competiciones escritos desde cero en **8 crates**,
sin motor externo. Equipos, jugadores, escudos y ligas se generan por código.

## Lo que hay

**Modos offline**
- Amistoso (con **reglas party**: serie al mejor de 1/3/5/7, sorteo de equipos,
  sin offside/faltas/tarjetas opcionales, primero a N goles, gol de oro y preset
  de balón), competición (con progreso guardado), **torneo local de 2 a 4
  humanos**, carrera de técnico, ser leyenda, entrenamiento jugable,
  **academia con medallas y estrellas**, **escenarios de práctica** y editor
  completo de equipos, jugadores, competiciones, reglas y formaciones.
- El motor de competiciones además resuelve **draft**, **series al mejor de X** y
  **escalera por divisiones** (`rb-comp`).
- **Multijugador local de 1 a 4 humanos** (dos bloques de teclado y dos gamepads):
  1P vs PC, 1v1, co-op, 2v1 y 2v2, con controles asignables por jugador, más
  **fútbol reducido 4v4** (cancha escalada, sin offside e IA propia).
- **Perfil local de progreso**: medallas por actividad (bronce, plata, oro),
  récords y estadísticas acumuladas en `saves/profile.json`.
- **Carrera profunda**: decisiones semanales, charla al plantel, cuerpo técnico
  con bonificaciones, confianza de la dirigencia, **entrenamiento individual por
  jugador**, cantera con desarrollo y retiro, y **agentes libres operados por la
  IA** (fichajes por necesidad y presupuesto, liberaciones y noticias).
- **Selecciones nacionales**: convocatoria de hasta 23, ciclo de 4 años,
  eliminatorias con cupos por confederación y partidos internacionales en la
  carrera, con historial propio.

**Partido**
- Reglas de juego (IFAB): offside, faltas, tarjetas, expulsiones, penales y tanda
  interactiva, manos, DOGSO, ley de la ventaja, lesiones, alargue y descuento.
  Las 17 leyes están investigadas y traducidas al motor en
  [REGLAS_Y_REFERENCIAS.md](docs/REGLAS_Y_REFERENCIAS.md).
- Set pieces humanas (tiro libre, córner, penal, lateral y saque de arco) que se
  juegan en vivo con los controles normales, con la mira del ejecutor en la
  cancha; remates con variantes (la altura se elige con los modificadores del
  remate), pases apuntados y filtrados, gambeta, barrida, clima, 13 cámaras,
  repeticiones, intro y resumen con MVP.
- **Playbook de pelota parada**: hasta cinco jugadas por equipo (córner, tiro
  libre y lateral) con roles por jugador, asignación por tipo de jugada, zona y
  botón, **cambio de ejecutor** en la ventana de decisión y transición que
  mantiene al equipo en el área mientras conserve la pelota.
- **Cambios y convocatoria configurables**: cantidad de cambios, ventanas,
  banco, convocados por partido, ventanas extra en alargue y cambios de
  emergencia por lesión o arquero expulsado.
- **Habilidades de jugador con efecto real**: pase incisivo, tiro colocado,
  trivela, anticipación, primer toque, marcaje, cabezazo, velocidad, físico,
  líder, especialista en penales y reflejos de arquero.
- **Moral de equipo**: reacciona a los eventos del partido (goles, atajadas,
  palos, tarjetas, penales), decae con el reloj, se resetea a medias en el
  entretiempo y afecta decisiones con un factor acotado.
- **HUD moderno por widgets**: cursor del jugador controlado, anillo direccional
  con barra de potencia, radar translúcido, tarjetas y panel de datos con
  estadísticas, fatiga y momentum de cada equipo.
- **Relato contextual con voz TTS argentina**: Piper TTS con `es_AR-daniela-high`
  (o SAPI, o texto si no hay voz) con síntesis asíncrona que no bloquea el hilo
  del juego, más público y música de menú sintetizados.

**Estrategia y formación**
- **Formaciones editables con 3 contextos**: inicio, con pelota y sin pelota,
  cada uno con su alineación y validación propia.
- **Posiciones secundarias**: cada jugador rinde en su puesto natural y en los
  alternativos declarados, con un factor de afinidad menor.
- **Game Plan avanzado**: instrucciones de equipo (presión, línea, amplitud,
  ritmo, estilo, marcaje, trampa de offside, agresividad, apoyo al ataque y
  fluidez), órdenes por jugador y 5 presets tácticos.

**Cancha y pantalla**
- Ventana nativa con presentación por software o GPU (wgpu), con fallback
  automático al rasterizador si no hay GPU: Win32 por FFI en Windows y `winit` +
  `softbuffer` en Linux.
- **Pantalla completa con resolución**: menú `F10` con las resoluciones del
  monitor, alternado con `F11`/`Alt+Enter`; arranca en fullscreen 720p y guarda
  la preferencia en `saves/display.json`.
- **Estadios por equipo con economía**: gradas, asientos, techo, iluminación,
  césped e instalaciones, con mejoras por niveles, recaudación por partido,
  mantenimiento y factor de hinchada.
- **Animación en capas**: locomoción, fintas y acciones mezcladas por parte del
  cuerpo, sin que una capa pise las articulaciones de otra.
- **Post-proceso en shaders** (corrección de color, viñeta y bloom) tanto en GPU
  como en software, **bloom GPU**, **red 3D reactiva**, **tribunas de fondo**
  detrás de ambos arcos, y **LOD humano con expresiones** que funde entre malla
  de detalle alto y bajo según el tamaño en pantalla.
- **Equipaciones por equipo**: patrón de camiseta, color secundario real en
  partido, equipación de arquero y alternativa, con resolución de choque entre
  equipos y árbitro manual.
- **HUD híbrido**: widgets modernos sobre la placa clásica (marcador, radar,
  tarjetas, fatiga y momentum), con costo medido por cuadro.

## Compilar y probar

```powershell
cargo test --workspace --offline
cargo run -p rb-app -- play
```

La suite lista **2.964 tests** en los 8 crates (ver [STATUS.md](STATUS.md) para el
desglose y las cifras verificadas del mundo de ejemplo).

Otros comandos:

```powershell
cargo run -p rb-app -- snapshot [dir]   # capturas BMP de menús, partido, HUD, 3D y tácticas (QA visual)
cargo run -p rb-app -- sim [semilla]    # partido detallado en consola
cargo run -p rb-app -- season          # liga completa simulada
cargo run -p rb-app -- demo            # el mundo de ejemplo, validado
cargo run -p rb-app -- watch           # partido IA vs IA en ventana
cargo run -p rb-app -- editor          # editor interactivo por consola
cargo run -p rb-app -- career          # carrera interactiva por consola
```

## Controles

Perfil **PES** activo por defecto (`P` o `Back` del gamepad cambia al perfil
Clásico).

- Teclado: `flechas` mover · `S`/`A` pase (o quite sin pelota) · `D` remate con
  carga (o presión) · `W` pase filtrado (o salida del arquero) · `Q` cambiar /
  modificador · `E` sprint · `Shift` tiro medido, freno y control cerrado ·
  `Ctrl` apuntado manual / amague · `C` cámara.
- Combinaciones: `Q+S` pared · `Q+W` pase bombeado · `Q+A` centro anticipado ·
  doble `A` centro raso · `Shift+D` tiro colocado · `Q+D` vaselina.
- Gamepad (XInput en Windows, evdev en Linux; hasta 2 en partido): `A` pase · `B` centro · `X` remate · `Y` filtrado ·
  `LB` modificador · `RB` sprint · `LT` apuntado manual · `RT` tiro/freno ·
  stick derecho filigrana o cambio dirigido · vibración en los eventos del
  partido.
- Menús: `W/S` mover · `Enter` elegir · números como atajo · `B` volver ·
  `H` inicio · `M` mute · `Q` salir · también con mouse.

En multijugador el segundo bloque de teclado usa el numérico (`Num0` pasar,
`Num1` rematar, `Num2` hueco, `Num3` quitar, `Num4` sprint, `Num5` cambiar,
`Num6` gambeta, `Num7` pared, `Num8` amague, `Num9` freno).

## Requisitos

- Rust estable (probado con 1.98.1).
- Windows o Linux para la ventana. En Windows usa Win32 por FFI, salida
  `waveOut` y XInput; en Linux usa `winit` + `softbuffer` (X11/Wayland; la
  verificación de [docs/PORT_LINUX.md](docs/PORT_LINUX.md) se hizo en X11), GPU
  por `wgpu` con handles nativos, audio ALSA por `dlopen` y gamepad por evdev.
  El detalle verificado y los pendientes están en
  [docs/PORT_LINUX.md](docs/PORT_LINUX.md).
- En Linux, el gamepad necesita permiso de lectura de `/dev/input/event*`
  (usuario en el grupo `input` o regla udev); sin eso simplemente no se
  detecta ningún mando.

## Estructura

| crate | qué hace |
|---|---|
| `rb-core` | matemática 2D, RNG determinista, JSON propio, fechas y clima |
| `rb-data` | modelo editable (equipos, jugadores, competiciones, reglas, formaciones, estadios), posiciones secundarias, ciclo de vida (desarrollo, retiro y cantera), persistencia e importadores |
| `rb-comp` | fixtures, tablas, llaves eliminatorias, temporada, formatos personalizados, draft, series y escalera |
| `rb-sim` | simulación de partido (física, IA, reglas, set pieces, playbook, tanda, entrenamiento) |
| `rb-render` | framebuffer software, cancha y estadio, HUD, sprites, ventana nativa (Win32 en Windows; `winit`/`softbuffer` en Linux) y presentación GPU (wgpu) |
| `rb-audio` | síntesis de sonidos, mezcla, ambiente de tribuna y clima, salida waveOut (Windows) o ALSA (Linux) |
| `rb-ui` | pantallas, modos offline, editor, carrera, Game Plan y playbook |
| `rb-app` | binario `rustball`: bucle de juego en ventana, CLI, consola interactiva y animación en capas |

Más detalle en [DESIGN.md](DESIGN.md) y [STATUS.md](STATUS.md). La arquitectura
real del código (crates, dependencias y flujo de datos de un frame y de un
partido) está en [docs/ARQUITECTURA.md](docs/ARQUITECTURA.md), y el motor de
partido paso a paso en [docs/PARTIDO.md](docs/PARTIDO.md). Los modos offline y
el progreso guardado están en [docs/MODOS_Y_PROGRESO.md](docs/MODOS_Y_PROGRESO.md).

## Contenido y datos

El mundo de ejemplo que genera el código tiene **938 equipos, 28140 jugadores y
88 competiciones** (ligas y copas con divisiones y selecciones, inspiradas en la
estructura de ligas de Argentina, Brasil, Inglaterra, España, Italia, Alemania,
Francia y otros países),
con nombres, escudos y colores ficticios creados por el propio proyecto. El
mundo completo es JSON legible (`World::save` / `World::load`) y se puede editar
desde el juego o con herramientas externas.

Para usar datos reales de clubes y planteles, las fuentes, licencias y riesgos
están documentados en [docs/DATOS_REALES.md](docs/DATOS_REALES.md): por defecto
sólo se empaqueta contenido propio (más Wikidata CC0 y OpenFootball cuando
corresponda), y cualquier otro dato se carga como importador opcional que aporta
el usuario.

El índice completo de documentación está en [docs/INDEX.md](docs/INDEX.md).

## Gráficos y rendimiento

La escena 3D del partido, la tanda y el entrenamiento se puede dibujar por
software o enviarse al pipeline GPU (wgpu) según esté disponible, con composición
en un solo frame (escena 2D + mallas 3D con z-buffer). Si no hay GPU, todo cae
automáticamente al rasterizador por software. El detalle de rendimiento y los
pendientes están en [STATUS.md](STATUS.md).

## Cómo se construyó

El proyecto se desarrolló desde **DeepSeek Harness** usando **SubQ Savant 1.4**
como agente de código. Savant trabajó sobre el workspace completo en una sola
sesión larga, sin chunking del código: migración del render 3D al pipeline GPU de
wgpu (manteniendo el rasterizador por software como fallback), eliminación de las
dependencias de datos propietarias, reescritura de gráficos y animación, motor de
reglas, tácticas, relato del partido, multijugador local, editor y economía de
estadios, con verificación continua contra la suite de tests del workspace.

## Capturas

![Menú principal](docs/media/menu_main.png)

![Partido jugable](docs/media/match_play.png)

![Perfil local con medallas](docs/media/profile.png)

![Asignación del playbook de pelota parada](docs/media/playbook_assignment.png)

![Demo animada](docs/media/demo.gif)

Las capturas PNG de `docs/media/` se regeneraron el 22/12/2026 desde el snapshot
actual (mundo de 938 equipos y 88 competiciones). Los GIF (`demo.gif` y
`social/`) son clips de una captura anterior. Todo se regenera con
`cargo run -p rb-app --offline -- snapshot target\shots_final` y la conversión de
los BMP a PNG/GIF con Pillow (ver [docs/media/README.md](docs/media/README.md)).

Más capturas en `docs/media/` y GIFs cortos en `docs/media/social/` (menú,
táctica, pelota parada y festejo).

## Licencia

MIT OR Apache-2.0. Ver [LICENSE-MIT](LICENSE-MIT) y [LICENSE-APACHE](LICENSE-APACHE).

Hecho desde **DeepSeek Harness** con **SubQ Savant**.
