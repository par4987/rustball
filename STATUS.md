# Rustball · Estado del proyecto

Resumen verificable del juego de fútbol en Rust con contenido propio.
Última verificación: **17/12/2026**.

## Verificación

| Comprobación | Resultado |
|---|---|
| `cargo check --workspace --offline` | OK (8 crates compilan) |
| `cargo test --workspace --offline -- --list` | 1.960 tests listados (el conteo crece con cada ola) |
| `cargo run -p rb-app -- demo` | `Temporada 2026 · 262 equipos · 4716 jugadores · 31 competiciones` · Validación: OK |

La suite completa se corre con `cargo test --workspace --offline`.

## Crates (8)

| crate | contenido |
|---|---|
| `rb-core` | matemática 2D, RNG determinista, JSON y fechas propios, clima |
| `rb-data` | modelo editable, persistencia, formaciones de 3 contextos, estadios, importadores, pirámide, selecciones y presets |
| `rb-comp` | fixtures, tablas, llaves, temporada completa y formatos personalizados |
| `rb-sim` | motor de partido: física, IA, reglas, set pieces, tanda, entrenamiento, Game Plan |
| `rb-render` | framebuffer, cancha/estadio, sprites, HUD moderno, escudos, clima, ventana Win32, presentación GPU y gamepad |
| `rb-audio` | síntesis, mezcla, ambiente de clima/tribuna, relato y salida waveOut |
| `rb-ui` | pantallas, modos offline, editor, carrera, leyenda y multijugador local |
| `rb-app` | bucle de juego en ventana, CLI y consola interactiva |

## Capacidades

- **Modos offline**: amistoso, competición con progreso guardado, carrera de
  técnico, ser leyenda, entrenamiento jugable y editor completo (equipos,
  jugadores, competiciones, reglas, formaciones).
- **Multijugador local de 1 a 4 humanos** (`MAX_HUMAN_SLOTS = 4`): cinco modos
  (1P vs PC, 1v1, co-op, 2v1 y 2v2) con dos bloques de teclado y dos gamepads.
- **Formaciones con 3 contextos** (`FormationContext::ALL`): inicio, con pelota y
  sin pelota, editables por separado y validadas.
- **Estrategia avanzada**: Game Plan con instrucciones de equipo (10 campos),
  órdenes por jugador (rol, deberes, funciones en pelota parada) y 5 presets.
- **Reglas de juego (IFAB)**: offside, faltas, tarjetas, expulsiones con
  reacomodo, penales y tanda interactiva, manos (Ley 12), DOGSO, SPA, fuerza
  excesiva, ley de la ventaja, lesiones, alargue y descuento.
- **Presentación**: HUD híbrido moderno (cursor, anillo de dirección con potencia
  y radar translúcido), cámara, repeticiones, intro y resumen con MVP.
- **Pantalla completa con resolución**: `F10` abre el menú de resoluciones del
  monitor, `F11`/`Alt+Enter` alterna; arranca en fullscreen 720p y se guarda en
  `saves/display.json`.
- **Audio y voz**: sonidos y música sintetizados; relato contextual con Piper TTS
  en español rioplatense (`es_AR-daniela-high`), SAPI o texto de fallback.
- **Estadios con economía**: 6 tipos de mejora hasta nivel 10, capacidad
  500–80.000, recaudación por partido, mantenimiento anual y factor de hinchada.
- **Datos**: contenido por defecto 100% propio (`World::sample`), mundo JSON
  editable e importadores opcionales aportados por el usuario.

## Contenido del mundo de ejemplo

`Temporada 2026 · 262 equipos · 4716 jugadores · 31 competiciones`, con
validación OK, según `cargo run -p rb-app -- demo`.

## Pendientes conocidos

- HUD por encima de las mallas 3D y medición GPU vs software en partido completo.
- Animaciones más ricas (más poses, transiciones y festejos en cancha).
- IA de compañeros más profunda (triangulaciones, rupturas coordinadas).
- Más contenido de ligas y competiciones con datos propios o abiertos.
- Balance fino y rendimiento en release.

## Cómo ejecutar

```powershell
cd rustball
cargo test --workspace --offline   # suite completa
cargo run -p rb-app -- play       # juego en ventana (menús, editor, partidos)
cargo run -p rb-app -- sim 42     # partido detallado en consola
cargo run -p rb-app -- season     # liga completa simulada
```
