# Rustball · Estado del proyecto

Resumen verificable del juego de fútbol en Rust inspirado en PES 2017.
Última verificación: **630 tests en el workspace** (`cargo test --workspace`)
y smokes de ventana de menú, partido 1P y 2P con salida 0.

## Cómo ejecutar

```powershell
cd rustball
cargo test --workspace          # toda la suite
cargo run -p rb-app -- play    # juego en ventana (menús, editor, partidos)
cargo run -p rb-app -- sim 42  # partido detallado en consola
cargo run -p rb-app -- season  # liga completa simulada
```

## Crates

| crate | contenido | tests |
|---|---|---|
| `rb-core` | matemática 2D, RNG determinista, JSON y fechas propios, clima | 16 |
| `rb-data` | modelo editable, persistencia, importadores PES/modernos, pirámide, selecciones y presets | 46 |
| `rb-comp` | fixtures, tablas, llaves, temporada completa y formatos personalizados | 38 |
| `rb-sim` | motor de partido: física, IA, reglas, set pieces, tanda, entrenamiento | 114 |
| `rb-render` | framebuffer, cancha/estadio, sprites, HUD, escudos, clima, ventana Win32 y gamepad | 147 |
| `rb-audio` | síntesis, mezcla, ambiente de clima/tribuna y salida waveOut | 43 |
| `rb-ui` | pantallas, modos offline, editor, carrera y leyenda | 146 + integración |
| `rb-app` | bucle de juego en ventana, CLI y consola interactiva | 29 |

## Contenido

- Base de PES 2017 importada: **501 equipos, 12.139 jugadores y 16 ligas**
  (`cargo run -p rb-data --example import_pes_db`).
- Planteles modernos con overall real de Transfermarkt aplicados sobre el mundo
  guardado: **533 equipos y 21.404 jugadores** en `saves/world.json`
  (`cargo run -p rb-data --example import_modern`).

## Modos offline

Amistoso (1P/2P local), Competición (con progreso guardado), Carrera de técnico,
Ser leyenda (carrera de jugador, con partidos jugables), Entrenamiento jugable
y Editor completo (equipos, jugadores, competiciones, reglas, formaciones).

## Partido

- Reglas: offside, faltas, tarjetas, expulsiones con reacomodo, penales,
  tanda interactiva, barrera, ley de la ventaja, lesiones, descuento, alargue.
- Mecánicas: pase apuntado y filtrado, remate con potencia y variantes (normal,
  bajo, bombeado), gambeta, barrida, set pieces (tiro libre, córner, penal,
  lateral, saque de arco), 2P local.
- IA: desmarques, uno-dos, cambio de banda, centros y cabezazos, cobertura,
  línea que se adelanta, urgencia por marcador, arqueros con salida y estirada.
- Presentación: clima con sonido, spin del balón, cámaras, animaciones
  (zancada, remate, salto, estirada, lean), HUD con escudos/descuento/radar,
  repeticiones, intro y resumen con MVP.
- Controles: teclado, gamepad XInput y mouse.

## Pendiente para acercarse al original

- Animaciones más ricas (más poses, transiciones, festejos en cancha).
- IA de compañeros más profunda (triangulaciones, rupturas coordinadas).
- Atributos reales de PES: la zona de stats de `Player.bin` no se pudo mapear
  todavía (documentado en las investigaciones del workspace).
- Más contenido de ligas y competiciones desde los datos modernos.

## Migración GPU (wgpu)

- Vendor offline de crates en `vendor_v2/` (sin schannel, vía Python/OpenSSL).
- `wgpu 31` + `winit` + `glam` integrados en `rb-render`.
- Pipeline GPU headless: render de triángulo y presentación del framebuffer completo (170 tests).
- Surface de la ventana Win32 conectada al juego; verificado en GPU real: `Intel(R) Iris(R) Xe Graphics`.
- Fallback automático al rasterizador por software si la GPU no está disponible.
- Pendiente: mover el render de la escena al pipeline GPU.


- Rendimiento (debug, partido de 600 frames con mallas 3D, `RUSTBALL_AUTOPLAY=1 RUSTBALL_FRAMES=600`): GPU 19.0–20.6 s vs software/DIB 16.2 s. El camino GPU todavía no gana en debug por la conversión del framebuffer a RGBA y el overhead de wgpu; falta medir en release y optimizar la subida de textura.
- `RUSTBALL_NO_GPU=1` fuerza el camino por software (fallback y comparación de rendimiento).

- Presentador GPU con recursos cacheados (pipeline, bind group, textura fuente y buffer RGBA reutilizados): 600 frames en 20.2 s vs 23.5 s originales (debug, -14%), con conversion framebuffer->RGBA por chunks.
- Composición de escena en un solo frame (`Window::present_scene`): una adquisición de surface, dos pasadas (framebuffer 2D como textura + lote de mallas 3D con z-buffer Depth32Float) y un `present`; pipeline de mallas, textura de profundidad y vertex buffer cacheados en `GpuPresenter`. Verificado en GPU real con `window_smoke` (triángulo girando sobre la cancha, salida 0).
- Vistas del juego enganchadas a `present_scene` (partido, tanda de penales y entrenamiento): `render_match`, `render_shootout` y `render_training` emiten vértices GPU en lugar de dibujar las mallas por software cuando la ventana tiene GPU activa; verificado con smokes de partido y entrenamiento de 200 frames en GPU real (salida 0) y 630+ tests del workspace en verde.
- Pendiente: HUD por encima de las mallas (hoy la pasada 3D se dibuja última), medición de rendimiento GPU vs software en partido completo y más vistas (festejo/repetición usan sprites 2D).
