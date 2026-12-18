//! Render software por framebuffer + ventana nativa.
//!
//! Estrategia actual (sin crates externos): ventana Win32 con GDI y un
//! framebuffer RGBA que se dibuja por DIB. Cuando haya red, este crate se puede
//! reemplazar por wgpu manteniendo la API de dibujo.
//!
//! Módulos:
//! - [`color`]: representación de color 0x00RRGGBB.
//! - [`crest`]: escudos de club procedurales y deterministas.
//! - [`framebuffer`]: buffer de píxeles y primitivas 2D.
//! - [`gamepad`]: entrada de mando (XInput en Windows, evdev en Linux).
//! - [`text`]: fuente bitmap 5x7 propia.
//! - [`pitch`]: cámara, cancha, jugadores, balón y HUD.
//! - [`presentation`]: festejo de gol, tarjetas, sustitución y transiciones.
//! - [`celebration`]: festejo de gol realista (contexto, compañeros y cámara).
//! - [`weather`]: partículas de lluvia y nieve sobre la escena.
//! - [`window`]: ventana Win32 nativa y eventos de entrada.

pub mod color;
pub mod crest;
pub mod display;
pub mod framebuffer;
pub mod gpu;
pub mod raster3d;
pub mod model3d;
pub use model3d::*;
pub use raster3d::*;
pub mod celebration;
pub mod fx;
pub mod gamepad;
pub mod hud;
pub mod hud_modern;
pub mod menu;
pub mod menu_match;
pub mod pitch;
pub mod post;
pub mod presentation;
pub mod scale;
mod sprite;
pub mod stadium;
pub mod text;
pub mod ui;
pub mod weather;
pub mod window;

pub use celebration::*;
pub use color::*;
pub use crest::*;
pub use display::*;
pub use framebuffer::*;
pub use fx::*;
pub use gamepad::*;
pub use hud::*;
pub use hud_modern::*;
pub use menu::*;
pub use menu_match::*;
pub use pitch::*;
pub use post::*;
pub use presentation::*;
pub use scale::*;
pub use stadium::*;
pub use text::*;
pub use ui::*;
pub use weather::*;
pub use window::*;
