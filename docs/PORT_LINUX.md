# Port a Linux

Documento de coordinación entre el desarrollo en Windows y el port a Linux.
Todo lo que sigue está respaldado por evidencia medida en una máquina Linux
(X11, Rust 1.100.1). Última verificación en Linux: **21/12/2026**; documentación
sincronizada el **22/12/2026** con `main` (`61dbb47`, 2925 tests listados en
`STATUS.md`).

## Estado del port

Completo salvo los pendientes de abajo: ventana, presentación GPU, audio y
gamepad tienen backend Linux, y el empaquetado Linux (tar.gz + AppImage) se
probó instalado en esta PC. PRs del port: **#5 mergeado** (empaquetado) y
**#4 abierto** (fixes de Linux) esperando revisión.

## Resumen

El juego está separado en 8 crates. La lógica (datos, competiciones,
simulación, UI, casi todo el render) es Rust portable y pasa su suite en Linux.
Las cuatro capas específicas de Windows ya tienen implementación Linux:

| Capa | Archivo | Implementación Windows | Implementación Linux |
|---|---|---|---|
| Ventana y presentación | `crates/rb-render/src/window.rs` | FFI `user32`/`gdi32`/`kernel32`, DIB + `BitBlt`/`StretchBlt` | `winit` (X11/Wayland) + `softbuffer` para software |
| Surface GPU | `crates/rb-render/src/gpu.rs` | `RawWindowHandle::Win32` sobre el HWND | `new_for_raw_handles` con Xlib/Xcb/Wayland |
| Gamepad | `crates/rb-render/src/gamepad.rs` | XInput cargado de `kernel32` | evdev (`/dev/input/event*`) sin crates |
| Audio | `crates/rb-audio/src/backend.rs` | `waveOut` de `winmm` | ALSA (`libasound.so.2`) por `dlopen` |
| Voz TTS | `crates/rb-audio/src/voice.rs` | Piper + SAPI | Piper; SAPI queda fuera (fallback a texto) |

## Estado verificado en Linux

Comandos y resultados en esta PC (Linux, X11, `DISPLAY=:0`):

| Comprobación | Resultado |
|---|---|
| `cargo check --workspace` | ✅ compila |
| `cargo test -p rb-core` | ✅ 16/16 |
| `cargo test -p rb-audio` | ✅ 306/306 |
| `cargo test -p rb-comp` | ✅ 123/123 |
| `cargo test -p rb-data` | ✅ 168/168 |
| `cargo test -p rb-sim` | ✅ 721/721 + integraciones (5, 6, 3, 1, 5, 1) |
| `cargo test -p rb-ui` | ✅ 396/396 + integraciones (6, 3, 6, 3, 2, 7, 7); ~40 min |
| `cargo test -p rb-render` | ✅ 361 passed, 4 ignored (incluye mapeo de teclas y evdev) |
| `cargo run -p rb-render --example window_smoke` | ✅ abre ventana X11 y presenta escena 3D + HUD |
| `cargo run -p rb-app -- watch 4 300` | ✅ partido IA vs IA en ventana |
| `cargo run -p rb-app -- play` | ✅ menú corriendo, con GPU y con `RUSTBALL_NO_GPU=1` |
| `cargo run -p rb-audio --example device_smoke` | ✅ ALSA abre, escribe y cierra limpio |
| `cargo run -p rb-app -- demo` | ✅ modo consola |

Las capturas del menú y de un partido en esta PC se verificaron visualmente
(pantalla completa escalada a 1366x768, cancha 3D, HUD, radar y jugadores en
movimiento).

> Los conteos de la tabla salen de corridas en Linux entre el 18 y el 21/12
> sobre distintos commits del port. El árbol actual (`main`, 22/12) tiene 2925
> tests listados; no se re-corrió la suite completa en Linux desde entonces:
> antes de publicar cifras nuevas, correr `cargo test --workspace` acá.

## Arquitectura del port

### Ventana (`rb-render/src/window.rs`)

- El módulo `#[cfg(windows)]` quedó **intacto**; el módulo no-Windows se
  reemplazó por un backend con `winit` 0.31 detrás de la misma
  `PlatformWindow`.
- `pump_app_events` (X11 y Wayland) conserva el bucle síncrono del juego:
  `poll_events` drena sin bloquear y traduce a `InputEvent`.
- Teclado: `KeyCode` físico → `Key`, con los mismos códigos que usa `rb-app`
  (`VK_OEM_*` para puntuación, `VK_NUMPAD*` para el teclado numérico).
  `F11` y `Alt+Enter` alternan pantalla completa sin llegar al juego.
- Mouse: posición de la ventana mapeada al framebuffer lógico con
  `scale::map_point`; botones izquierdo/derecho/medio; resize y close.
- Presentación por software con `softbuffer` (shm de X11/Wayland): el
  framebuffer se escala con `scale_into` (bilineal + letterbox) al tamaño de la
  ventana. La GPU, cuando está activa, tiene prioridad.
- Pantalla completa, resoluciones del monitor (`video_modes`), tamaño de
  escritorio, título, tamaño de cliente y `render_size`.

### GPU (`rb-render/src/gpu.rs`)

- `GpuContext::new_for_raw_handles` / `GpuPresenter::new_for_raw_handles`
  reciben `RawDisplayHandle` + `RawWindowHandle` de winit. El constructor Win32
  conserva el mismo comportamiento.
- `softbuffer` es dependencia **solo de plataformas no-Windows**
  (`[target.'cfg(not(windows))'.dependencies]`).

### Audio (`rb-audio/src/backend.rs`)

- `libasound.so.2` se carga con `dlopen` (no hay headers de ALSA en el build) y
  se resuelven solo las funciones usadas.
- Dispositivo no bloqueante: si el buffer está lleno, el bloque queda pendiente
  para el próximo `pump`; recupera underruns con `snd_pcm_recover`.
- La síntesis y la mezcla no cambiaron.

### Gamepad (`rb-render/src/gamepad.rs`)

- `platform_linux`: lee `/dev/input/event*` sin crates (ioctl de libc para
  capacidades y rangos de ejes, lectura no bloqueante con `O_NONBLOCK`).
- Detecta mandos por capacidades (`EV_ABS` + `EV_KEY`, ejes X/Y, botón
  `BTN_SOUTH`/`BTN_TRIGGER`), reescanea cada ~2 s para hot-plug y llena
  `RawGamepadState` (bits XInput, gatillos 0..=255, sticks -32768..=32767 con
  Y invertida a la convención de XInput).
- El mapeo a `GamepadState`, deadzones y vibración por patrón siguen siendo
  código compartido.
- **Requiere permiso de lectura**: usuario en el grupo `input` (o regla
  udev/uaccess). Sin permiso, simplemente no se detecta ningún mando.
- La vibración por force-feedback de evdev todavía no está implementada:
  `set_gamepad_vibration` devuelve `false` en Linux.

## Contrato de plataforma (no romper sin coordinar)

Estas APIs las comparten la rama Windows y el port Linux. Cualquier cambio de
firma o semántica debe acordarse entre ambas ramas.

- `rb_render::window::{Window, InputEvent, Key, MouseButton}`:
  - `Window`: `open`, `poll_events`, `poll_gamepads`, `present`,
    `present_scene`, `present_scene_with_overlays`, `hwnd`, `enable_gpu`,
    `gpu_active`, `set_post`, `is_open`, `size`, `render_size`,
    `set_fullscreen`, `is_fullscreen`, `toggle_fullscreen`,
    `available_resolutions`, `desktop_size`, `set_client_size`, `set_title`,
    `close`.
  - `InputEvent::{KeyDown, KeyUp, MouseMove, MouseDown, MouseUp, Resize, Close}`.
  - `Key` (incluye `Other(u32)` con códigos virtuales Win32).
- `rb_render::gamepad::{GamepadState, RawGamepadState, GamepadButtons,
  GamepadDeadzone}`: el mapeo crudo→normalizado es compartido; el backend de
  cada plataforma solo llena `RawGamepadState`.
- `rb_audio::backend::Backend` (interno): `open(sample_rate)` y
  `pump(&mut Mixer)`.
- Uso de códigos Win32 desde `rb-app`: `Key::Other(0xDB/0xDD/0xBD/0xBB/0xBA/
  0xDE/0xBC/0xBE)` para `[] -= ;' ,.` en `window_ui.rs` (relacionado con
  `key_char`).

## Entorno de referencia (esta PC)

- Sesión X11 (`DISPLAY=:0`, sin `WAYLAND_DISPLAY`). Mesa con GL/EGL y Vulkan
  presentes (wgpu usa `llvmpipe` como adaptador en esta máquina); `libX11.so.6`,
  `libXext.so.6`, `libXrandr.so.2`, `libasound.so.2` disponibles en runtime.
- **No hay headers de desarrollo ni `pkg-config`**: lo que necesite enlazar
  X11/ALSA debe usar `dlopen` o un crate que ya lo haga (winit usa `x11-dl`;
  wgpu carga Vulkan/GL en runtime; softbuffer y el backend ALSA usan dlopen).
- `/dev/input/event*` es `root:input 660` y el usuario de esta PC no está en
  el grupo `input`: no se pudo probar un gamepad real acá.

## Pendientes

1. **Gamepad**: probar con un mando físico (esta PC no tiene y el usuario no
   está en el grupo `input`), implementar vibración por force-feedback y
   evaluar gatillos que no expongan `ABS_Z`/`ABS_RZ`.
2. **Wayland**: no está disponible en esta PC; el backend hay que probarlo en
   otra máquina (o contenedor con weston headless).
3. **Voz**: `piper_dirs` solo mira `LOCALAPPDATA`; agregar
   `$XDG_DATA_HOME`/`~/.local/share/rustball/tts` en Linux. `tools/tts` solo
   descarga `piper_windows_amd64.zip`; para Linux existe
   `piper_linux_x86_64.tar.gz`. SAPI sigue siendo Windows-only (correcto).
4. **`Cargo.lock`**: el del repo no tiene checksums (se generó con `vendor_v2/`);
   en una máquina con crates.io cargo lo reescribe. Conviene regenerarlo y
   commitearlo para no verlo como cambio en cada build. Verificado el 22/12/2026:
   `Cargo.lock` commiteado sin ninguna línea `checksum =`.
5. **`glam`** sigue declarado en `rb-render` sin uso (warning de cargo).
6. **Documentación**: `README.md`, `STATUS.md`, `docs/INDEX.md` y
   `docs/ARQUITECTURA.md` ya describen el proyecto para Windows y Linux
   (sincronizados el 21/12/2026); mantenerlos al día si cambia el estado del
   port.
7. **CI**: no hay workflows (`.github/workflows` no existe); conviene un job
   Linux (`cargo test --workspace`). `rb-ui` tarda ~40 min y `rb-sim` ~13 min
   en esta PC.

## Pendientes de diseño (generales, no exclusivos de Linux)

Son lógica **compartida** entre Windows y Linux, no del port: se acuerdan entre
ramas y se prueban jugando en ambas plataformas antes de tocarlos. Detalle de
la auditoría del 18/12/2026.

- **Bloque "numpad" del 2° teclado**: la UI lo llama numpad, pero el mapeo de
  controles usa la fila superior de dígitos (`Key::Num0..Num9`); el teclado
  numérico físico llega como `Key::Other(VK_NUMPAD*)` y no dispara acciones.
  Pasa igual en Windows; es una decisión de diseño (remapear o renombrar la UI).
- **Doble deadzone en sticks**: el movimiento usa la calibración del usuario y
  las acciones vuelven a aplicar `STICK_DEADZONE` fijo (0.35) sobre el valor
  ya calibrado (`controls.rs`, `window_ui.rs`).
- **Barra de potencia cruzada**: `pad_shoot_hold` se indexa por pad pero el HUD
  de la ranura 0 lee el índice 0.
- **Layout de teclado US-only**: `Key` se arma con códigos virtuales de Win32
  (y `KeyCode` físico en Linux), así que la entrada de texto asume QWERTY US.
- **Enter+Escape en el mismo lote** del menú de pantalla: el Enter se descarta
  en silencio (benigno, pero ambiguo).

## Pendientes de diseño (auditoría, requieren coordinación)

Estos hallazgos son lógica **compartida** entre Windows y Linux: cambiarlos
altera el juego en ambas plataformas, así que se acuerdan entre ramas y se
prueban jugando antes de tocar código.

- **Doble deadzone en sticks**: el movimiento aplica la calibración del usuario
  (`apply_stick_axes`, `crates/rb-app/src/window_ui.rs:14683`) y las acciones
  vuelven a aplicar `STICK_DEADZONE` fijo (0,35) sobre el valor ya calibrado
  (`MoveAxes::from_stick`, `crates/rb-app/src/controls.rs:105`, `:389-403`).
- **Layout de teclado US-only**: `Key` se arma con códigos virtuales de Win32
  (y `KeyCode` físico en Linux), así que la entrada de texto asume QWERTY US.
- **Enter+Escape en el mismo lote** del menú de pantalla: el Enter se descarta
  en silencio (benigno, pero ambiguo).

## Verificación en Linux

```bash
cargo check --workspace
cargo test --workspace
cargo run -p rb-app -- demo
cargo run -p rb-app -- snapshot /tmp/capturas
cargo run -p rb-render --example window_smoke
cargo run -p rb-app -- play
cargo run -p rb-audio --example device_smoke -- --audible
cargo run -p rb-audio --example voice_demo
```

## Reglas de coordinación entre ramas

1. **No tocar `#[cfg(windows)]` desde el port Linux**: el código Win32 se mueve
   solo si es un movimiento mecánico acordado.
2. Mantener congelado el contrato de plataforma de la sección anterior; todo
   cambio de firma se avisa en este documento.
3. El backend Linux va en su propio módulo (`platform_linux`, `#[cfg(not(windows))]`
   en `window.rs`) para minimizar conflictos de merge con la rama Windows.
4. Los tests de `rb-core`/`rb-data`/`rb-comp`/`rb-sim`/`rb-ui`/`rb-audio` deben
   seguir pasando en ambas plataformas; los de layout FFI de `window.rs` quedan
   dentro de `#[cfg(windows)]`.

## Riesgos

- `winit` 0.31 es beta: la API puede cambiar; el workspace declara
  `0.31.0-beta.5` (rango caret, no un pin exacto).
- El rendimiento del rasterizador por software no se midió formalmente; con
  `llvmpipe` anda a 720p y el camino GPU es preferible cuando hay drivers.
- Sin headers de desarrollo, cualquier enfoque que enlace X11/ALSA en build
  time va a fallar en esta PC; el port usa dlopen o crates que lo hacen.
