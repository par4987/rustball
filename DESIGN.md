# Rustball · Diseño técnico

Juego de fútbol en Rust con **solo modos offline**, editor completo y
competiciones personalizadas.

## Objetivo de calidad

El norte es el feel del fútbol de consola clásico: control de balón con peso,
pases con contexto, remates con dirección/efecto, defensa con timing, IA de
compañeros que se desmarcan, cámara de cancha, HUD y transmisión. No se copia
ningún asset ni código propietario: el comportamiento se reconstruye a partir de
la experiencia de juego. Todos los datos y gráficos son propios/generados.

## Restricciones del entorno (importante)

> **Nota (18/12/2026):** este apartado describe el arranque del proyecto y se
> conserva como contexto histórico. Hoy el workspace vendoriza sus dependencias
> y tiene presentación GPU (wgpu) opcional además del rasterizador por software.

- Esta máquina **no tiene red** hacia crates.io y el cache local no trae
  `wgpu`/`winit`/`bevy`/`glam`.
- Regla: **cero dependencias externas** hasta que haya red. Usar solo `std`.
- Ventana y render se hacen con **FFI directo a Win32/GDI** desde `rb-render`.
- JSON propio en `rb-core::json`.
- El día que haya red se puede reemplazar el renderer por `wgpu` sin tocar la
  lógica del juego (mantener la API de dibujo).

## Crates

| crate | responsabilidad | no debe depender de |
|---|---|---|
| `rb-core` | matemática 2D, RNG determinista, JSON, fechas | nadie |
| `rb-data` | modelo editable (equipos, jugadores, competiciones, reglas), persistencia, validación | comp/sim/render |
| `rb-comp` | fixtures, tablas, llaves eliminatorias, temporada, formatos custom | sim/render |
| `rb-sim` | simulación de partido: física, IA, reglas, sustituciones, eventos | render/ui |
| `rb-render` | framebuffer software, primitivas, ventana Win32, HUD, cámara | data/sim |
| `rb-audio` | síntesis de sonidos, mezcla, ambiente de tribuna y clima, salida waveOut | data/sim |
| `rb-ui` | pantallas, modos offline, editor, flujos de carrera | render/sim (idealmente) |
| `rb-app` | binario: une todo y parsea CLI |

## Modelo de datos (`rb-data`)

- Ids tipados: `TeamId`, `PlayerId`, `CompetitionId`.
- `Player`: posición, atributos (14), edad, pie, condición, forma, equipo.
- `Team`: colores, tácticas/formación editable, plantel, presupuesto.
- `Competition`: `rules` (incluye **sustituciones por competición**, banco,
  alargue, penales, puntos) + `format` (grupos, llaves, ida/vuelta, tercer puesto).
- `World`: contenedor completo con JSON legible. Es lo que guarda el editor.
- La fuente de verdad es `World`; todo cambio pasa por métodos de edición
  (`set_substitutions`, `add_team`, `transfer_player`, ...) y `validate()`.

## Simulación (`rb-sim`)

- Paso fijo determinista (60 Hz lógico). Misma semilla => mismo partido.
- Cancha en metros (105 x 68), coordenadas 2D + altura del balón.
- Por jugador: posición, velocidad, stamina, atributos, rol de IA.
- IA en capas: decisión individual + comportamiento de equipo (línea, presión,
  marca, desmarque) según `Tactics`.
- Reglas: saques, córners, offside, faltas, tarjetas, penales, alargue,
  **sustituciones limitadas por `CompetitionRules::substitutions`**.
- Modos de uso: `step(dt)` para partido jugable y `simulate_to_end()` rápido
  para simular temporadas enteras.

## Competiciones (`rb-comp`)

- `round_robin` (ida/vuelta), tabla con desempates, cuadro eliminatorio con
  byes/agregado/penales/tercer puesto.
- `season.rs`: calendario, estado de cada competición, resultados, clasificación
  para copas continentales, ascensos/descensos.
- `CustomCompetitionSpec`: el usuario define equipos, grupos, clasificados,
  ida/vuelta y reglas (incluidas sustituciones).

## Render (`rb-render`)

- Framebuffer `Vec<u32>` 0x00RRGGBB + primitivas.
- Ventana Win32 (clase registrada, mensajes, resize) y presentación por DIB.
- Cámara proyectando la cancha 2D a pantalla (perspectiva simple), jugadores
  como sprites/círculos con sombra, HUD (marcador, tiempo, radar).
- Texto con fuente bitmap propia (5x7) para no depender de GDI al dibujar.

## UI y modos (`rb-ui`)

Menú principal, amistoso, competiciones (liga/copa/grupos/custom), carrera
(estilo Master League offline), entrenamiento, editor de equipos/jugadores/
competiciones/reglas, ajustes, guardado/carga. Navegación con teclado y mouse.

## Roadmap

- **M0 (hecho):** workspace, modelo de datos, JSON, fixtures/tablas/llaves,
  framebuffer, stubs compilando.
- **M1 (hecho):** partido simulado completo + render de cancha + ventana.
- **M2 (hecho):** temporada completa (liga + copa), simulador rápido, modo
  competición jugable.
- **M3 (hecho):** editor completo de equipos/jugadores/competiciones/reglas y
  editor visual de formación.
- **M4 (hecho):** modos: amistoso, competición, carrera de técnico, carrera de
  jugador, entrenamiento jugable, práctica de arquero; guardado/carga.
- **M5 (hecho):** pulido de feel: spin del balón, variantes de remate,
  cámaras, audio dinámico, menú de pausa táctico, IA de desmarques y uno-dos.
- **M6 (en curso):** balance fino y rendimiento en release; el contenido de
  equipos/ligas y las animaciones ya crecieron (ver [STATUS.md](STATUS.md)).

## Convenciones

- Código e identificadores en inglés; textos de UI y comentarios en español.
- Todo cambio de lógica lleva tests unitarios.
- No tocar archivos fuera del scope asignado en la tarea compartida.
- Antes de terminar: `cargo test --workspace` en `rustball/`.
