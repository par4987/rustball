# Port a Linux

Documento de coordinación entre el desarrollo en Windows y el port a Linux.
Todo lo que sigue está respaldado por evidencia tomada en esta máquina Linux
(X11, Rust 1.100.1). Última verificación: **18/12/2026**.

> **Actualización (18/12/2026):** el error que bloqueaba la compilación ya se
> corrigió (`enable_gpu` en el stub no-Windows, commit `f50797e`), así que
> `cargo check --workspace` compila en Linux. El **backend de ventana** (y los de
> audio, gamepad y voz) siguen pendientes según el plan por fases. Las secciones
> que describen el árbol roto quedan como registro histórico.

## Resumen

El juego está separado en 8 crates. La lógica (datos, competiciones,
simulación, UI, casi todo el render) es Rust portable y ya pasa su suite en
Linux. Lo específico de Windows está acotado a cuatro capas de plataforma
(ventana/presentación, audio, gamepad y voz SAPI). El workspace **ya compila** en
Linux con el stub no-Windows; falta el backend de ventana para poder jugar.

| Capa | Archivo | Implementación Windows | Necesario en Linux |
|---|---|---|---|
| Ventana y presentación | `crates/rb-render/src/window.rs` | FFI `user32`/`gdi32`/`kernel32`, DIB + `BitBlt`/`StretchBlt` | backend Linux (winit X11/Wayland o X11 nativo) + presentación software |
| Surface GPU | `crates/rb-render/src/gpu.rs` | `RawWindowHandle::Win32` sobre el HWND | handle por plataforma (Xlib/Xcb/Wayland) |
| Gamepad | `crates/rb-render/src/gamepad.rs` | XInput cargado de `kernel32` | `evdev`/`gilrs` (o diferir) |
| Audio | `crates/rb-audio/src/backend.rs` | `waveOut` de `winmm` | ALSA o PulseAudio por dlopen (o `cpal`) |
| Voz TTS | `crates/rb-audio/src/voice.rs` | Piper + SAPI | Piper para Linux; SAPI queda fuera |

## Estado verificado en Linux

Comandos y resultados en esta PC (Linux, X11, `DISPLAY=:0`):

| Comprobación | Resultado |
|---|---|
| `cargo check --workspace` | ✅ Compila (el error de `enable_gpu` se corrigió en `f50797e`) |
| `cargo test -p rb-core` | ✅ 16/16 |
| `cargo test -p rb-audio` | ✅ 306/306 |
| `cargo test -p rb-comp` | ✅ 123/123 |
| `cargo test -p rb-data` | ✅ 168/168 |
| `cargo test -p rb-sim` | ✅ 721/721 + integraciones (5, 6, 3, 1, 5, 1) |
| `cargo test -p rb-ui` | ⏳ 396 tests en ejecución al cierre de este documento; sin fallas hasta el corte |

### El error de compilación (histórico, ya corregido)

```text
error[E0599]: no method named `enable_gpu` found for struct `PlatformWindow`
   --> crates/rb-render/src/window.rs:252:23
```

`Window::enable_gpu` (parte común) llama a `self.platform.enable_gpu()`, pero el
stub no-Windows (`window.rs:1396-1483`) no implementaba ese método. Era el
**único** error del crate; ya se agregó el stub (commit `f50797e`).

> Falta el backend real de ventana para ejecutar `play` en Linux; `demo` y
> `snapshot` no dependen de la ventana.

## Entorno de referencia (esta PC)

- Sesión X11 (`DISPLAY=:0`, sin `WAYLAND_DISPLAY`). Mesa con GL/EGL y Vulkan
  presentes; `libX11.so.6`, `libXext.so.6`, `libXrandr.so.2`, `libasound.so.2`,
  `libpulse-simple.so.0` disponibles en runtime.
- **No hay headers de desarrollo ni `pkg-config`** (`/usr/include/X11`,
  `/usr/include/alsa`, `/usr/include/pulse` no existen; no hay `libX11.so` para
  enlazar, solo `.so.6`). Por eso: lo que necesite enlazar X11/ALSA debe usar
  **dlopen** o un crate que ya lo haga (winit usa `x11-dl`; wgpu carga Vulkan/GL
  en runtime).
- `winit` 0.31 soporta `pump_app_events` en X11 y Wayland (verificado en las
  fuentes del crate), así que se puede conservar el bucle síncrono del juego.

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
  GamepadDeadzone}`: el mapeo crudo→normalizado es compartido; un backend Linux
  solo debe llenar `RawGamepadState`.
- `rb_audio::backend::Backend` (interno): `open(sample_rate)` y
  `pump(&mut Mixer)`.
- Uso de códigos Win32 desde `rb-app`: `Key::Other(0xDB/0xDD/0xBD/0xBB/0xBA/
  0xDE/0xBC/0xBE)` para `[] -= ;' ,.` en `window_ui.rs:15975-15976` y
  `window_ui.rs:20103-20110` (relacionado con `key_char`, `window_ui.rs:20058`).

## Cambios necesarios, archivo por archivo

### 1. `crates/rb-render/src/window.rs` (bloqueante principal)

Hoy: módulo `platform` Windows con FFI a `user32`/`gdi32`/`kernel32` (ventana,
`WndProc`, DIB 32 bits, presentación GDI, teclado `VK_*`, fullscreen con
`SetWindowPos`, resoluciones con `EnumDisplaySettingsW`, escritorio con
`GetSystemMetrics`) y un stub no-Windows.

Necesario:
1. **Corregir el stub**: agregar `enable_gpu` (1 línea) para que compile en Linux.
2. **Backend Linux real** detrás de la misma `PlatformWindow`:
   - creación de ventana y bucle de eventos;
   - traducción de eventos a `InputEvent` (teclado, mouse con mapeo
     `scale::map_point` usando `RENDER_SIZE`, resize, close);
   - `present`/`present_scene*`: presentación del framebuffer;
   - fullscreen, tamaño de cliente, título, resoluciones del monitor y tamaño
     de escritorio;
   - `render_size`, `is_open`, `size`, `close`.
3. **Mapeo de teclado**: `KeyCode` (winit/evdev) → `Key`, cubriendo letras,
   números, flechas, F1-F12, modificadores y los códigos `Other(...)` que usa
   `rb-app`. Alternativa a coordinar: reemplazar `Key::Other(vk)` por variantes
   neutras (`Key::Minus`, `Key::BracketLeft`, …) en `rb-app`.
4. **Pantalla completa y resoluciones**: usar la API de monitores del backend.

Opciones de implementación:

| Opción | Pros | Contras |
|---|---|---|
| **A. winit + wgpu** (recomendada; `winit` ya está en `rb-render/Cargo.toml` aunque sin usar) | X11 y Wayland, DPI, fullscreen y monitores resueltos; `pump_app_events` permite conservar el bucle síncrono; poco FFI propia | Integrar `ApplicationHandler` al bucle actual; la presentación por software no la cubre winit (ver punto 2) |
| B. X11 nativo por FFI (estilo Win32) | Cero crates nuevos, bucle idéntico, presentación software directa (`XPutImage`/`XShmPutImage`) | Solo X11 (Wayland vía XWayland); ~1000-1500 líneas de FFI; en esta PC obliga a dlopen de `libX11.so.6`/`libXext`/`libXrandr` |
| C. Wayland nativo por FFI | Nativo en escritorios modernos | Mucho más complejo (buffers shm, sin API global); no recomendado como primer paso |

Estructura sugerida para trabajar en paralelo sin conflictos: dividir
`window.rs` en `window/mod.rs` (API común), `window/win32.rs` (mover el código
actual sin cambios) y `window/linux.rs` (nuevo). Es un movimiento mecánico que
la rama Windows debería hacer (o aceptar) antes de que el port toque el archivo.

### 2. `crates/rb-render/src/gpu.rs`

`GpuContext::new_for_hwnd` (`gpu.rs:798-870`) construye la surface con
`RawWindowHandle::Win32` y `RawDisplayHandle::Windows` sin `cfg`. En Linux
compila pero falla en runtime (cae a software). Necesario:

- generalizar a `new_for_raw_handle(...)` (o `new_for_window(&impl HasWindowHandle)`);
- por plataforma: Win32 (actual), `Xlib`/`Xcb` + `XlibDisplayHandle`/`XcbDisplayHandle`,
  o `Wayland` + `WaylandDisplayHandle`;
- `GpuPresenter::new` recibe el handle nativo en lugar de `hwnd: isize`;
- decidir el fallback software (ver punto 3).

El resto del presentador (pipeline, post-proceso, meshes, resize) es portable.

### 3. Presentación por software (decisión)

En Windows el fallback es GDI (DIB + `BitBlt`). En Linux hay que elegir:

- **Siempre por wgpu**: si hay Vulkan o GL (Mesa llvmpipe cubre equipos sin
  GPU), se presenta por surface. Menos código, pero exige driver GL/Vulkan.
- **Agregar `softbuffer`**: presenta por X11 SHM / Wayland shm sin GPU. Un
  crate nuevo, pero garantiza el fallback real.

Recomendación: empezar con wgpu siempre (ya es dependencia) y agregar
`softbuffer` solo si se quiere paridad estricta con el fallback de Windows.

### 4. `crates/rb-audio/src/backend.rs`

Hoy `waveOut` (winmm) con triple buffering; en Linux el stub devuelve error y el
motor queda mudo (`AudioEngine::default()` cae a `silent()`). La síntesis y
mezcla son portables (306 tests en Linux). Opciones:

| Opción | Pros | Contras |
|---|---|---|
| **A. dlopen `libasound.so.2` (ALSA)** con FFI propia | Universal en Linux; cero dependencias de build | API verbosa; `snd_pcm_writei` puede bloquear |
| **B. dlopen `libpulse-simple.so.0`** | API mínima (`pa_simple_new/write/drain/free`), ~150 líneas; presente en esta PC | Requiere servidor Pulse/PipeWire-pulse |
| C. `cpal` | Estándar | Requiere `libasound2-dev` + `pkg-config` para compilar (no están en esta PC) |
| D. Backend nulo | Cero trabajo | El juego sigue mudo en Linux |

Recomendación: A o B por dlopen (coherente con el estilo del repo); si se elige
A, evaluar hilo de audio con ring buffer para no bloquear el frame.

### 5. `crates/rb-render/src/gamepad.rs`

XInput solo existe en Windows; fuera de Windows `read_raw_gamepad` devuelve
`None` (compila y degrada a teclado/mouse). Para Linux: leer `evdev`
(`/dev/input/event*`, requiere permisos del grupo `input`) o `gilrs`, y llenar
`RawGamepadState` (ejes -32768..=32767, gatillos 0..=255, bits de botones
XInput). El mapeo posterior y las deadzones ya están testeados y son
compartidos. Es opcional para el primer milestone.

### 6. `crates/rb-audio/src/voice.rs`

- SAPI es Windows-only y ya está `cfg(windows)`-gateado: en Linux el fallback a
  texto es el comportamiento correcto (no hay que portarlo).
- Piper es multiplataforma: `find_in_path` ya busca `piper` sin extensión y
  `PIPER_BINARY_NAMES` prefiere `piper` fuera de Windows.
- Falta: `piper_dirs` (`voice.rs:2463`) solo mira `LOCALAPPDATA`; agregar
  `$XDG_DATA_HOME`/`~/.local/share/rustball/tts` en Linux.
- `tools/tts` (README y `download_tts.py`) solo baja `piper_windows_amd64.zip`;
  para Linux existe `piper_linux_x86_64.tar.gz`. Documentar/portar la descarga.

### 7. `Cargo.toml` / `Cargo.lock`

- `winit` y `glam` figuran como dependencias de `rb-render` sin uso (warning de
  cargo). Si se adopta winit para la ventana, `glam` queda removible.
- El `Cargo.lock` del repo no tiene checksums (fue generado con el `vendor_v2/`
  local): en una máquina con crates.io cargo lo reescribe agregándolos.
  Conviene regenerarlo y commitearlo para que no aparezca como cambio en cada
  build Linux.
- Si se agregan crates de plataforma (`softbuffer`, `gilrs`, `cpal`), declararlos
  en `[workspace.dependencies]` como ya se hace con `wgpu`/`winit`.

### 8. `crates/rb-app` (sin cambios funcionales esperados)

- `window_ui.rs` y `cli.rs` usan solo la API de `Window`; si se mantiene el
  contrato, no requieren cambios.
- Revisar los usos de `Key::Other(vk)` si se decide cambiar el mapeo de teclas.
- `snapshot` (headless) y los modos de consola (`demo`, `sim`, `season`,
  `editor`, `career`) no dependen de la ventana: son la primera verificación
  útil en Linux.

### 9. Documentación y CI

- `README.md` (requisitos: "Windows para la ventana"), `STATUS.md`,
  `docs/ARQUITECTURA.md` y comentarios de `window.rs`/`backend.rs`/`gamepad.rs`
  describen el proyecto como Windows-only.
- `tools/tts/README.md` es Windows-only.
- No hay CI: agregar un job Linux (`cargo test --workspace` en ubuntu-latest).
  Ojo con el tiempo: `rb-sim` tarda ~13 min en esta PC.

## Plan por fases (con criterio de aceptación)

| Fase | Alcance | Aceptación |
|---|---|---|
| **0. Compilar** ✅ | Stub `enable_gpu` corregido (`f50797e`) | `cargo check --workspace` verde en Linux |
| **1. Baseline** | Correr toda la suite en Linux | `cargo test --workspace` pasa (sin `rb-render` de ventana) |
| **2. Ventana** | Backend Linux (winit recomendado) + teclado/mouse/resize/título/fullscreen/resoluciones | `cargo run -p rb-render --example window_smoke` abre ventana; `cargo run -p rb-app -- play` corre en X11 |
| **3. GPU** | Surface por plataforma + decisión de fallback software | `RUSTBALL_NO_GPU=0` presenta por GPU y sin GPU sigue andando |
| **4. Audio** | Backend ALSA o Pulse por dlopen | `cargo run -p rb-audio --example device_smoke -- --audible` suena |
| **5. Gamepad** | evdev/gilrs → `RawGamepadState` | mando detectado en el menú y en partido |
| **6. Voz y docs** | XDG para Piper, piper Linux, README/ARQUITECTURA, CI | docs actualizados; CI Linux verde |

Dependencias entre fases: 2 desbloquea `play`/`watch`; 4 y 5 son independientes
entre sí y de 3.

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
   solo si es un movimiento mecánico acordado (p. ej. split en módulos).
2. Mantener congelado el contrato de plataforma de la sección anterior; todo
   cambio de firma se avisa en este documento.
3. El backend Linux nuevo va en su propio módulo/archivo para minimizar
   conflictos de merge con la rama Windows.
4. Los tests de `rb-core`/`rb-data`/`rb-comp`/`rb-sim`/`rb-ui`/`rb-audio` deben
   seguir pasando en ambas plataformas; los de layout FFI de `window.rs` quedan
   dentro de `#[cfg(windows)]`.

## Riesgos y pendientes

- `winit` 0.31 es beta: la API puede cambiar; está pinneada en el workspace.
- El rendimiento del rasterizador por software en Linux no se midió todavía
  (debería ser equivalente; Mesa llvmpipe es más lento que GDI en algunos casos).
- Wayland no está disponible en esta PC: el backend Wayland habrá que probarlo
  en otra máquina (o contenedor con weston headless).
- Sin headers de desarrollo, cualquier enfoque que enlace X11/ALSA en build
  time va a fallar en esta PC; usar dlopen o crates que lo hagan.
- `rb-ui` tiene 396 tests lentos (minutos): tenerlo en cuenta para timeouts de
  CI.
