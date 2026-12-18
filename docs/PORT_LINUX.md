# Port a Linux

Análisis del estado actual y plan de port. Evidencia tomada del código de este repo.

## Resumen

El juego está separado en 8 crates. La lógica (datos, competiciones, simulación, UI, casi todo el render) es Rust portable. Lo específico de Windows está acotado a tres capas de plataforma, y las tres ya tienen un `cfg(not(windows))` de respaldo que permite compilar el resto en Linux.

| Capa | Archivo | Implementación Windows | Workaround Linux propuesto |
|---|---|---|---|
| Ventana y presentación | `crates/rb-render/src/window.rs` | FFI `user32`/`gdi32`, DIB + `BitBlt`/`StretchBlt` | `winit` (ya vendorizado) + surface de wgpu (X11/Wayland) |
| Gamepad | `crates/rb-render/src/gamepad.rs` | XInput cargado con `LoadLibraryW` | `gilrs` o SDL2 (o un backend vacío al principio) |
| Audio | `crates/rb-audio/src/backend.rs` | `waveOut` de `winmm` | `cpal` (ALSA/PipeWire) o backend nulo |
| Voz TTS | `crates/rb-audio/src/voice.rs` | Piper + SAPI | Piper para Linux; sin SAPI cae a texto |

Portables sin cambios: `rb-core`, `rb-data`, `rb-comp`, `rb-sim`, `rb-ui` y en `rb-render` el framebuffer, el rasterizador 3D, cancha, estadio, HUD, menús, post-proceso y el presentador `gpu.rs` (wgpu es multiplataforma).

## Orden de trabajo propuesto

1. **Compilar y testear lo portable en Linux**: `cargo test -p rb-core -p rb-data -p rb-comp -p rb-sim -p rb-ui --offline`. Debería pasar sin cambios.
2. **`rb-render` compilando**: adaptar `window.rs` para que la rama no-Windows exponga la misma API que usa `rb-app` (`present`, `poll_events`, `size`, `set_title`, `close`, `enable_gpu`, `gpu_active`, `hwnd`...). Opciones: (a) backend `winit` + wgpu, (b) mantener el stub y compilar sólo lo headless (snapshots, tests de render) primero.
3. **`rb-audio`**: backend `cpal` o nulo detrás de la misma interfaz. La síntesis y mezcla son puras.
4. **`rb-app`**: revisar rutas de archivos (`saves/`, separadores) y cualquier API Win32 usada directamente.
5. **Gamepad y TTS**: opcionales, al final.

## Verificación en Linux

- `cargo check --workspace --offline`
- `cargo test -p rb-core -p rb-data -p rb-comp -p rb-sim -p rb-ui --offline`
- `cargo test -p rb-render --offline` (los tests headless no necesitan ventana)
- Después del port de ventana: `cargo run -p rb-app -- play` bajo X11/Wayland.

## Notas de dependencias

- `wgpu` y `winit` están vendorizados en `vendor_v2/`; para Linux hacen falta sus crates de plataforma (wayland/x11, alsa/pipewire) que hoy no están vendorizados. Sin red habrá que vendorizarlos también.
- `cargo` en Windows no tiene TLS por schannel en esta máquina; en Linux con OpenSSL normal no debería ser problema.

## Qué NO se pudo verificar

- Que el workspace compile en Linux: no hay máquina Linux en esta sesión y no hay cross-toolchain ni crates de plataforma Linux vendorizados.
- El rendimiento del rasterizador por software en Linux: debería ser equivalente, pero no se midió.
