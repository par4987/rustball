//! Ventana Win32 nativa con FFI directa a `user32`/`gdi32`/`kernel32`.
//!
//! No usa crates externos. La presentación del framebuffer se hace con un DIB
//! de 32 bits (`CreateDIBSection`) y `BitBlt`/`StretchBlt` sobre el DC de la
//! ventana. Los mensajes de Windows se traducen a [`InputEvent`].
//!
//! Limitación conocida: está pensado para una ventana por hilo, que es lo que
//! necesita el juego. En plataformas no Windows se compila un fallback que
//! devuelve [`std::io::ErrorKind::Unsupported`] al abrir.

use std::io;

use crate::framebuffer::Framebuffer;
use crate::gamepad::{self, GamepadState, MAX_GAMEPADS};
use crate::gpu::GpuPostParams;

/// Teclas reconocidas por la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    Escape,
    Enter,
    Space,
    Tab,
    Backspace,
    Left,
    Right,
    Up,
    Down,
    Shift,
    Ctrl,
    Alt,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    /// Cualquier otra tecla, con su código virtual de Win32.
    Other(u32),
}

impl Key {
    /// Traduce un código virtual de Win32 (`VK_*`) a una tecla propia.
    pub fn from_vk(vk: u32) -> Key {
        match vk {
            0x08 => Key::Backspace,
            0x09 => Key::Tab,
            0x0D => Key::Enter,
            0x10 => Key::Shift,
            0x11 => Key::Ctrl,
            0x12 => Key::Alt,
            0x1B => Key::Escape,
            0x20 => Key::Space,
            0x25 => Key::Left,
            0x26 => Key::Up,
            0x27 => Key::Right,
            0x28 => Key::Down,
            0x30 => Key::Num0,
            0x31 => Key::Num1,
            0x32 => Key::Num2,
            0x33 => Key::Num3,
            0x34 => Key::Num4,
            0x35 => Key::Num5,
            0x36 => Key::Num6,
            0x37 => Key::Num7,
            0x38 => Key::Num8,
            0x39 => Key::Num9,
            0x41 => Key::A,
            0x42 => Key::B,
            0x43 => Key::C,
            0x44 => Key::D,
            0x45 => Key::E,
            0x46 => Key::F,
            0x47 => Key::G,
            0x48 => Key::H,
            0x49 => Key::I,
            0x4A => Key::J,
            0x4B => Key::K,
            0x4C => Key::L,
            0x4D => Key::M,
            0x4E => Key::N,
            0x4F => Key::O,
            0x50 => Key::P,
            0x51 => Key::Q,
            0x52 => Key::R,
            0x53 => Key::S,
            0x54 => Key::T,
            0x55 => Key::U,
            0x56 => Key::V,
            0x57 => Key::W,
            0x58 => Key::X,
            0x59 => Key::Y,
            0x5A => Key::Z,
            0x70 => Key::F1,
            0x71 => Key::F2,
            0x72 => Key::F3,
            0x73 => Key::F4,
            0x74 => Key::F5,
            0x75 => Key::F6,
            0x76 => Key::F7,
            0x77 => Key::F8,
            0x78 => Key::F9,
            0x79 => Key::F10,
            0x7A => Key::F11,
            0x7B => Key::F12,
            other => Key::Other(other),
        }
    }
}

/// Botones del mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Evento de entrada generado por la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    KeyDown(Key),
    KeyUp(Key),
    MouseMove { x: i32, y: i32 },
    MouseDown { button: MouseButton, x: i32, y: i32 },
    MouseUp { button: MouseButton, x: i32, y: i32 },
    Resize { width: usize, height: usize },
    Close,
}

/// Decodifica la posición del mouse de un `LPARAM` (dos enteros de 16 bits).
#[cfg_attr(not(windows), allow(dead_code))]
fn mouse_position(lparam: isize) -> (i32, i32) {
    let x = (lparam & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

/// Decodifica el tamaño de cliente de un `LPARAM` de `WM_SIZE`.
#[cfg_attr(not(windows), allow(dead_code))]
fn size_from_lparam(lparam: isize) -> (usize, usize) {
    let width = (lparam & 0xFFFF) as u16 as usize;
    let height = ((lparam >> 16) & 0xFFFF) as u16 as usize;
    (width, height)
}

/// Ventana nativa con su framebuffer de presentación.
pub struct Window {
    platform: platform::PlatformWindow,
}

impl Window {
    /// Abre una ventana de `width` x `height` píxeles de área de cliente.
    pub fn open(width: u32, height: u32, title: &str) -> io::Result<Window> {
        Ok(Window {
            platform: platform::PlatformWindow::open(width, height, title)?,
        })
    }

    /// Procesa los mensajes pendientes y devuelve los eventos generados.
    pub fn poll_events(&mut self) -> Vec<InputEvent> {
        self.platform.poll_events()
    }

    /// Estado actual de hasta dos gamepads conectados (XInput).
    ///
    /// Es polling directo: no consume ni altera la cola de
    /// [`Window::poll_events`] de teclado y mouse.
    pub fn poll_gamepads(&self) -> [Option<GamepadState>; MAX_GAMEPADS] {
        gamepad::poll_gamepads()
    }

    /// Copia el framebuffer a la ventana (por DIB).
    pub fn present(&mut self, fb: &Framebuffer) {
        self.platform.present(fb)
    }

    /// Presenta el framebuffer y un lote de mallas 3D en un solo frame.
    ///
    /// Con GPU disponible compone dos pasadas (2D + mallas con z-buffer) y
    /// presenta una vez; si no, cae al framebuffer por software.
    pub fn present_scene(&mut self, fb: &Framebuffer, vertices: &[crate::gpu::GpuVertex]) {
        self.platform.present_scene(fb, vertices)
    }

    /// Presenta el framebuffer y las mallas 3D recortadas fuera de `overlays`.
    ///
    /// `overlays` son los paneles de UI opacos ya dibujados en el framebuffer,
    /// en coordenadas lógicas `(x, y, ancho, alto)`: las mallas 3D no se
    /// dibujan encima de ellos (menú de pausa, estrategia, cambios, pelota
    /// parada). Sin GPU cae al framebuffer por software, que ya tiene el orden
    /// correcto.
    pub fn present_scene_with_overlays(
        &mut self,
        fb: &Framebuffer,
        vertices: &[crate::gpu::GpuVertex],
        overlays: &[crate::gpu::OverlayRect],
    ) {
        self.platform
            .present_scene_with_overlays(fb, vertices, overlays)
    }

    /// Handle nativo de la ventana (HWND en Windows) para crear surfaces de GPU.
    pub fn hwnd(&self) -> isize {
        self.platform.hwnd()
    }

    /// Activa la presentación por GPU (si hay una disponible).
    pub fn enable_gpu(&mut self) {
        self.platform.enable_gpu();
    }

    /// `true` si la presentación por GPU está activa.
    pub fn gpu_active(&self) -> bool {
        self.platform.gpu_active()
    }

    /// Ajustes de post-proceso que aplica el shader de la GPU en la próxima
    /// presentación.
    ///
    /// Con GPU activa el camino correcto es no hacer post en CPU (se aplicaría
    /// dos veces) y pasar los parámetros acá antes de presentar. Sin GPU el
    /// valor se descarta: el post lo hace el código de software.
    pub fn set_post(&mut self, params: GpuPostParams) {
        self.platform.set_post(params);
    }

    /// `false` cuando se pidió cerrar la ventana.
    pub fn is_open(&self) -> bool {
        self.platform.is_open()
    }

    /// Tamaño actual del área de cliente en píxeles.
    pub fn size(&self) -> (usize, usize) {
        self.platform.size()
    }

    /// Tamaño lógico del último framebuffer presentado.
    ///
    /// Es el tamaño al que se mapean las coordenadas del mouse: con la imagen
    /// escalada o con barras, un clic sigue apuntando al píxel correcto.
    pub fn render_size(&self) -> (usize, usize) {
        self.platform.render_size()
    }

    /// Entra o sale de pantalla completa (sin bordes, cubriendo el monitor).
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.platform.set_fullscreen(fullscreen);
    }

    /// `true` si la ventana está en pantalla completa.
    pub fn is_fullscreen(&self) -> bool {
        self.platform.is_fullscreen()
    }

    /// Alterna pantalla completa y devuelve el estado nuevo.
    pub fn toggle_fullscreen(&mut self) -> bool {
        self.platform.toggle_fullscreen()
    }

    /// Resoluciones que reporta el monitor, tal cual (puede haber repetidos).
    pub fn available_resolutions(&self) -> Vec<(u32, u32)> {
        self.platform.available_resolutions()
    }

    /// Resolución actual del escritorio (monitor principal).
    pub fn desktop_size(&self) -> (u32, u32) {
        self.platform.desktop_size()
    }

    /// Redimensiona el área de cliente; en pantalla completa no hace nada.
    pub fn set_client_size(&mut self, width: u32, height: u32) {
        self.platform.set_client_size(width, height);
    }

    /// Cambia el título de la ventana.
    pub fn set_title(&mut self, title: &str) {
        self.platform.set_title(title);
    }

    /// Pide cerrar la ventana.
    pub fn close(&mut self) {
        self.platform.close();
    }
}

#[cfg(windows)]
mod platform {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::io;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};

    use crate::framebuffer::Framebuffer;
    use crate::scale::fit_rect;

    use super::{mouse_position, size_from_lparam, InputEvent, Key, MouseButton};

    type Hwnd = *mut c_void;
    type Hdc = *mut c_void;
    type Hinstance = *mut c_void;
    type Lresult = isize;

    const WM_DESTROY: u32 = 0x0002;
    const WM_SIZE: u32 = 0x0005;
    const WM_PAINT: u32 = 0x000F;
    const WM_CLOSE: u32 = 0x0010;
    const WM_QUIT: u32 = 0x0012;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_KEYUP: u32 = 0x0101;
    const WM_SYSKEYDOWN: u32 = 0x0104;
    const WM_SYSKEYUP: u32 = 0x0105;
    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONDOWN: u32 = 0x0204;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_MBUTTONDOWN: u32 = 0x0207;
    const WM_MBUTTONUP: u32 = 0x0208;

    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_EX_WINDOWEDGE: u32 = 0x0000_0100;
    const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
    const WS_EX_DLGMODALFRAME: u32 = 0x0000_0001;
    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const CW_USEDEFAULT: i32 = -2147483648;
    const SW_SHOW: i32 = 5;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SWP_NOOWNERZORDER: u32 = 0x0200;
    const MONITOR_DEFAULTTONEAREST: u32 = 0x0000_0002;
    const PM_REMOVE: u32 = 0x0001;
    const SIZE_MINIMIZED: u32 = 1;
    const SRCCOPY: u32 = 0x00CC_0020;
    const BLACKNESS: u32 = 0x0000_0042;
    /// `HALFTONE`: interpolación suave al estirar con GDI.
    const HALFTONE: i32 = 4;
    /// `VK_F11` y `VK_RETURN`, para los atajos de pantalla completa.
    const VK_F11: u32 = 0x7A;
    const VK_RETURN: u32 = 0x0D;
    const DIB_RGB_COLORS: u32 = 0;
    const BI_RGB: u32 = 0;
    const ERROR_CLASS_ALREADY_EXISTS: i32 = 1410;
    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;

    // Los campos de estas estructuras existen por layout de FFI: varios no se
    // leen en Rust pero deben estar para que el tamaño sea el correcto.
    #[allow(dead_code)]
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    impl Rect {
        fn width(self) -> i32 {
            self.right - self.left
        }

        fn height(self) -> i32 {
            self.bottom - self.top
        }
    }

    /// `MONITORINFO`: rectángulo del monitor y del área de trabajo.
    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }

    /// `DEVMODEW` completo (220 bytes en Win64).
    ///
    /// Se declaran todos los campos para no escribir más allá del buffer: la
    /// API llena la estructura entera aunque solo se lean el tamaño y el modo.
    #[allow(dead_code)]
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct DevModeW {
        device_name: [u16; 32],
        spec_version: u16,
        driver_version: u16,
        size: u16,
        driver_extra: u16,
        fields: u32,
        /// Unión de impresora (8 shorts) o posición de pantalla (POINTL + 2 DWORD).
        union_payload: [u8; 16],
        color: i16,
        duplex: i16,
        y_resolution: i16,
        tt_option: i16,
        collate: i16,
        form_name: [u16; 32],
        log_pixels: u16,
        bits_per_pel: u32,
        pels_width: u32,
        pels_height: u32,
        display_flags: u32,
        display_frequency: u32,
        icm_method: u32,
        icm_intent: u32,
        media_type: u32,
        dither_type: u32,
        reserved1: u32,
        reserved2: u32,
        panning_width: u32,
        panning_height: u32,
    }

    impl DevModeW {
        fn zeroed() -> DevModeW {
            unsafe { std::mem::zeroed() }
        }
    }

    #[allow(dead_code)]
    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[allow(dead_code)]
    #[repr(C)]
    struct PaintStruct {
        hdc: Hdc,
        f_erase: i32,
        rc_paint: Rect,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[allow(dead_code)]
    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> Lresult>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        hbr_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[allow(dead_code)]
    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[allow(dead_code)]
    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 3],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> Hinstance;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(wnd_class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: Hwnd,
            menu: *mut c_void,
            instance: Hinstance,
            param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> Lresult;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn PeekMessageW(
            msg: *mut Msg,
            hwnd: Hwnd,
            filter_min: u32,
            filter_max: u32,
            remove: u32,
        ) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> Lresult;
        fn ShowWindow(hwnd: Hwnd, cmd_show: i32) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn GetDC(hwnd: Hwnd) -> Hdc;
        fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
        fn BeginPaint(hwnd: Hwnd, paint: *mut PaintStruct) -> Hdc;
        fn EndPaint(hwnd: Hwnd, paint: *const PaintStruct) -> i32;
        fn AdjustWindowRectEx(rect: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
        fn LoadCursorW(instance: Hinstance, cursor_name: *const u16) -> *mut c_void;
        fn PostQuitMessage(exit_code: i32);
        fn SetProcessDPIAware() -> i32;
        fn GetWindowLongW(hwnd: Hwnd, index: i32) -> i32;
        fn SetWindowLongW(hwnd: Hwnd, index: i32, value: i32) -> i32;
        fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn SetWindowPos(
            hwnd: Hwnd,
            insert_after: Hwnd,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
        fn MonitorFromWindow(hwnd: Hwnd, flags: u32) -> Hwnd;
        fn GetMonitorInfoW(monitor: Hwnd, info: *mut MonitorInfo) -> i32;
        fn EnumDisplaySettingsW(
            device_name: *const u16,
            mode_num: u32,
            dev_mode: *mut DevModeW,
        ) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
        fn CreateDIBSection(
            hdc: Hdc,
            info: *const BitmapInfo,
            usage: u32,
            bits: *mut *mut c_void,
            section: *mut c_void,
            offset: u32,
        ) -> *mut c_void;
        fn SelectObject(hdc: Hdc, object: *mut c_void) -> *mut c_void;
        fn DeleteObject(object: *mut c_void) -> i32;
        fn DeleteDC(hdc: Hdc) -> i32;
        fn BitBlt(
            dest: Hdc,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            src: Hdc,
            src_x: i32,
            src_y: i32,
            rop: u32,
        ) -> i32;
        fn StretchBlt(
            dest: Hdc,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            src: Hdc,
            src_x: i32,
            src_y: i32,
            src_width: i32,
            src_height: i32,
            rop: u32,
        ) -> i32;
        fn SetStretchBltMode(hdc: Hdc, mode: i32) -> i32;
        fn PatBlt(hdc: Hdc, x: i32, y: i32, width: i32, height: i32, rop: u32) -> i32;
        fn SetBrushOrgEx(hdc: Hdc, x: i32, y: i32, previous: *mut Point) -> i32;
    }

    thread_local! {
        static EVENTS: RefCell<Vec<InputEvent>> = const { RefCell::new(Vec::new()) };
        static CLOSED: Cell<bool> = const { Cell::new(false) };
        /// Último DIB presentado: (memdc, ancho, alto) para repintar en WM_PAINT.
        static LAST_FRAME: Cell<(isize, i32, i32)> = const { Cell::new((0, 0, 0)) };
        /// Tamaño lógico del último framebuffer: base del mapeo del mouse.
        static RENDER_SIZE: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
        /// F11/Alt+Enter pedido desde el wnd_proc (se aplica al hacer polling).
        static DISPLAY_TOGGLE: Cell<bool> = const { Cell::new(false) };
    }

    fn push_event(event: InputEvent) {
        EVENTS.with(|queue| queue.borrow_mut().push(event));
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn mouse_button(msg: u32) -> Option<MouseButton> {
        match msg {
            WM_LBUTTONDOWN | WM_LBUTTONUP => Some(MouseButton::Left),
            WM_RBUTTONDOWN | WM_RBUTTONUP => Some(MouseButton::Right),
            WM_MBUTTONDOWN | WM_MBUTTONUP => Some(MouseButton::Middle),
            _ => None,
        }
    }

    /// Traduce coordenadas de cliente a coordenadas del framebuffer lógico.
    ///
    /// El framebuffer puede estar escalado con barras: sin este mapeo el mouse
    /// apuntaría a otro botón al maximizar o en pantalla completa.
    fn map_mouse(hwnd: Hwnd, x: i32, y: i32) -> (i32, i32) {
        let (render_w, render_h) = RENDER_SIZE.with(|size| size.get());
        if render_w == 0 || render_h == 0 {
            return (x, y);
        }
        let mut rect: Rect = unsafe { std::mem::zeroed() };
        if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
            return (x, y);
        }
        let client = (rect.width().max(0) as u32, rect.height().max(0) as u32);
        if client.0 == 0 || client.1 == 0 {
            return (x, y);
        }
        crate::scale::map_point(x, y, (render_w as u32, render_h as u32), client)
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> Lresult {
        match msg {
            WM_CLOSE => {
                push_event(InputEvent::Close);
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                CLOSED.with(|closed| closed.set(true));
                PostQuitMessage(0);
                0
            }
            WM_SIZE => {
                let (width, height) = size_from_lparam(l_param);
                if w_param as u32 != SIZE_MINIMIZED && width > 0 && height > 0 {
                    push_event(InputEvent::Resize { width, height });
                }
                DefWindowProcW(hwnd, msg, w_param, l_param)
            }
            WM_KEYDOWN => {
                // Bit 30 del lparam: la tecla ya estaba apretada (auto-repeat).
                let repeat = (l_param & (1 << 30)) != 0;
                if w_param as u32 == VK_F11 {
                    // F11 alterna pantalla completa; la ventana lo aplica al
                    // hacer polling (el wnd_proc no tiene estado propio).
                    if !repeat {
                        DISPLAY_TOGGLE.with(|toggle| toggle.set(true));
                    }
                    0
                } else {
                    push_event(InputEvent::KeyDown(Key::from_vk(w_param as u32)));
                    0
                }
            }
            WM_KEYUP => {
                push_event(InputEvent::KeyUp(Key::from_vk(w_param as u32)));
                0
            }
            // Las teclas de sistema se reenvían para conservar Alt+F4, F10, etc.
            WM_SYSKEYDOWN => {
                let repeat = (l_param & (1 << 30)) != 0;
                // Alt+Enter (bit 29 del lparam = contexto Alt) alterna pantalla completa.
                if w_param as u32 == VK_RETURN && (l_param & (1 << 29)) != 0 {
                    if !repeat {
                        DISPLAY_TOGGLE.with(|toggle| toggle.set(true));
                    }
                    0
                } else {
                    push_event(InputEvent::KeyDown(Key::from_vk(w_param as u32)));
                    DefWindowProcW(hwnd, msg, w_param, l_param)
                }
            }
            WM_SYSKEYUP => {
                push_event(InputEvent::KeyUp(Key::from_vk(w_param as u32)));
                DefWindowProcW(hwnd, msg, w_param, l_param)
            }
            WM_MOUSEMOVE => {
                let (x, y) = mouse_position(l_param);
                let (x, y) = map_mouse(hwnd, x, y);
                push_event(InputEvent::MouseMove { x, y });
                0
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                let (x, y) = mouse_position(l_param);
                let (x, y) = map_mouse(hwnd, x, y);
                if let Some(button) = mouse_button(msg) {
                    push_event(InputEvent::MouseDown { button, x, y });
                }
                0
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                let (x, y) = mouse_position(l_param);
                let (x, y) = map_mouse(hwnd, x, y);
                if let Some(button) = mouse_button(msg) {
                    push_event(InputEvent::MouseUp { button, x, y });
                }
                0
            }
            WM_PAINT => {
                let mut paint: PaintStruct = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut paint);
                let (memdc, width, height) = LAST_FRAME.with(|frame| frame.get());
                let mut rect: Rect = std::mem::zeroed();
                GetClientRect(hwnd, &mut rect);
                let client_w = rect.width();
                let client_h = rect.height();
                if memdc != 0 && width > 0 && height > 0 && client_w > 0 && client_h > 0 {
                    let fit = fit_rect(
                        (width as u32, height as u32),
                        (client_w as u32, client_h as u32),
                    );
                    // Fondo negro detrás de la imagen: las barras del letterbox.
                    PatBlt(hdc, 0, 0, client_w, client_h, BLACKNESS);
                    if fit.width as i32 == width && fit.height as i32 == height {
                        BitBlt(
                            hdc,
                            fit.x,
                            fit.y,
                            fit.width as i32,
                            fit.height as i32,
                            memdc as Hdc,
                            0,
                            0,
                            SRCCOPY,
                        );
                    } else {
                        SetStretchBltMode(hdc, HALFTONE);
                        let mut previous: Point = std::mem::zeroed();
                        SetBrushOrgEx(hdc, 0, 0, &mut previous);
                        StretchBlt(
                            hdc,
                            fit.x,
                            fit.y,
                            fit.width as i32,
                            fit.height as i32,
                            memdc as Hdc,
                            0,
                            0,
                            width,
                            height,
                            SRCCOPY,
                        );
                    }
                }
                EndPaint(hwnd, &paint);
                0
            }
            // El fondo lo pinta el framebuffer: evitamos que Windows lo borre.
            WM_ERASEBKGND => 1,
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    /// DIB de 32 bits respaldado por memoria, listo para `BitBlt`.
    struct Dib {
        memdc: Hdc,
        bitmap: *mut c_void,
        old_bitmap: *mut c_void,
        bits: *mut c_void,
        width: i32,
        height: i32,
    }

    impl Dib {
        fn create(width: i32, height: i32) -> io::Result<Dib> {
            unsafe {
                let memdc = CreateCompatibleDC(null_mut());
                if memdc.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let mut info: BitmapInfo = std::mem::zeroed();
                info.header.bi_size = size_of::<BitmapInfoHeader>() as u32;
                info.header.bi_width = width;
                // Altura negativa: filas de arriba hacia abajo, igual que el framebuffer.
                info.header.bi_height = -height;
                info.header.bi_planes = 1;
                info.header.bi_bit_count = 32;
                info.header.bi_compression = BI_RGB;

                let mut bits: *mut c_void = null_mut();
                let bitmap =
                    CreateDIBSection(memdc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
                if bitmap.is_null() || bits.is_null() {
                    let err = io::Error::last_os_error();
                    DeleteDC(memdc);
                    return Err(err);
                }
                let old_bitmap = SelectObject(memdc, bitmap);
                Ok(Dib {
                    memdc,
                    bitmap,
                    old_bitmap,
                    bits,
                    width,
                    height,
                })
            }
        }
    }

    impl Drop for Dib {
        fn drop(&mut self) {
            unsafe {
                if !self.memdc.is_null() {
                    if !self.old_bitmap.is_null() {
                        SelectObject(self.memdc, self.old_bitmap);
                    }
                    if !self.bitmap.is_null() {
                        DeleteObject(self.bitmap);
                    }
                    DeleteDC(self.memdc);
                }
            }
        }
    }

    /// Posición y estilos de la ventana antes de entrar a pantalla completa.
    #[derive(Clone, Copy)]
    struct WindowedPlacement {
        style: u32,
        ex_style: u32,
        rect: Rect,
    }

    /// Implementación de ventana para Windows.
    pub struct PlatformWindow {
        hwnd: Hwnd,
        dib: Option<Dib>,
        gpu: Option<crate::gpu::GpuPresenter>,
        /// Datos para restaurar la ventana al salir de pantalla completa.
        saved: Option<WindowedPlacement>,
        fullscreen: bool,
    }

    impl PlatformWindow {
        pub fn open(width: u32, height: u32, title: &str) -> io::Result<PlatformWindow> {
            let width = width.max(1) as i32;
            let height = height.max(1) as i32;
            unsafe {
                // Evita el escalado borroso en pantallas con DPI alto.
                SetProcessDPIAware();

                let instance = GetModuleHandleW(null());
                if instance.is_null() {
                    return Err(io::Error::last_os_error());
                }

                let class_name = wide("RustballWindowClass");
                let title_wide = wide(title);
                let wnd_class = WndClassW {
                    // CS_HREDRAW | CS_VREDRAW: repintar al cambiar el tamaño.
                    style: 0x0003,
                    lpfn_wnd_proc: Some(wnd_proc),
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: instance,
                    h_icon: null_mut(),
                    h_cursor: LoadCursorW(null_mut(), 32512 as *const u16), // IDC_ARROW
                    hbr_background: null_mut(),
                    lpsz_menu_name: null(),
                    lpsz_class_name: class_name.as_ptr(),
                };
                if RegisterClassW(&wnd_class) == 0 {
                    let err = io::Error::last_os_error();
                    if err.raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS) {
                        return Err(err);
                    }
                }

                let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
                let mut rect = Rect {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                };
                AdjustWindowRectEx(&mut rect, style, 0, 0);

                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    title_wide.as_ptr(),
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    null_mut(),
                    null_mut(),
                    instance,
                    null_mut(),
                );
                if hwnd.is_null() {
                    return Err(io::Error::last_os_error());
                }

                // Si quedó un WM_QUIT de una ventana anterior, lo descartamos.
                let mut msg: Msg = std::mem::zeroed();
                while PeekMessageW(&mut msg, null_mut(), WM_QUIT, WM_QUIT, PM_REMOVE) != 0 {}

                CLOSED.with(|closed| closed.set(false));
                ShowWindow(hwnd, SW_SHOW);
                UpdateWindow(hwnd);
                SetFocus(hwnd);

                Ok(PlatformWindow {
                    hwnd,
                    dib: None,
                    gpu: None,
                    saved: None,
                    fullscreen: false,
                })
            }
        }

        pub fn poll_events(&mut self) -> Vec<InputEvent> {
            unsafe {
                let mut msg: Msg = std::mem::zeroed();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        CLOSED.with(|closed| closed.set(true));
                        break;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            // F11 / Alt+Enter capturados por el wnd_proc.
            if DISPLAY_TOGGLE.with(|toggle| toggle.replace(false)) {
                self.toggle_fullscreen();
            }
            let events = EVENTS.with(|queue| std::mem::take(&mut *queue.borrow_mut()));
            // La surface de la GPU sigue el tamaño real del área de cliente.
            if events
                .iter()
                .any(|event| matches!(event, InputEvent::Resize { .. }))
            {
                let (width, height) = self.size();
                if let Some(gpu) = &mut self.gpu {
                    gpu.resize_if_needed(width as u32, height as u32);
                }
            }
            events
        }

        /// Handle nativo de la ventana.
        pub fn hwnd(&self) -> isize {
            self.hwnd as isize
        }

        /// Activa la presentación por GPU si está disponible.
        pub fn enable_gpu(&mut self) {
            if self.gpu.is_none() && !self.hwnd.is_null() {
                let (width, height) = self.size();
                self.gpu =
                    crate::gpu::GpuPresenter::new(self.hwnd as isize, width as u32, height as u32);
                if let Some(presenter) = &self.gpu {
                    eprintln!("GPU activa: {}", presenter.adapter_name());
                }
            }
        }

        /// `true` si la presentación por GPU está activa.
        pub fn gpu_active(&self) -> bool {
            self.gpu.is_some()
        }

        /// Post-proceso del shader para la próxima presentación (sin GPU se
        /// descarta: el post lo hace el camino de software).
        pub fn set_post(&mut self, params: crate::gpu::GpuPostParams) {
            if let Some(gpu) = &mut self.gpu {
                gpu.set_post(params);
            }
        }

        /// Resoluciones que reporta el monitor principal.
        pub fn available_resolutions(&self) -> Vec<(u32, u32)> {
            let mut modes = Vec::new();
            unsafe {
                let mut index = 0u32;
                loop {
                    let mut mode = DevModeW::zeroed();
                    mode.size = size_of::<DevModeW>() as u16;
                    if EnumDisplaySettingsW(null(), index, &mut mode) == 0 {
                        break;
                    }
                    if mode.pels_width > 0 && mode.pels_height > 0 {
                        modes.push((mode.pels_width, mode.pels_height));
                    }
                    index += 1;
                    // Tope defensivo: un driver roto no puede colgar el juego.
                    if index > 512 {
                        break;
                    }
                }
            }
            modes
        }

        /// Resolución actual del escritorio (monitor principal).
        pub fn desktop_size(&self) -> (u32, u32) {
            unsafe {
                (
                    GetSystemMetrics(SM_CXSCREEN).max(1) as u32,
                    GetSystemMetrics(SM_CYSCREEN).max(1) as u32,
                )
            }
        }

        pub fn is_fullscreen(&self) -> bool {
            self.fullscreen
        }

        /// Alterna pantalla completa y devuelve el estado nuevo.
        pub fn toggle_fullscreen(&mut self) -> bool {
            self.set_fullscreen(!self.fullscreen);
            self.fullscreen
        }

        /// Entra o sale de pantalla completa sin bordes, cubriendo el monitor.
        ///
        /// En pantalla completa manda el tamaño del monitor: el framebuffer
        /// lógico (la resolución elegida) se escala con aspecto preservado.
        pub fn set_fullscreen(&mut self, fullscreen: bool) {
            if self.hwnd.is_null() || fullscreen == self.fullscreen {
                return;
            }
            unsafe {
                if fullscreen {
                    let mut rect: Rect = std::mem::zeroed();
                    GetWindowRect(self.hwnd, &mut rect);
                    let style = GetWindowLongW(self.hwnd, GWL_STYLE) as u32;
                    let ex_style = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
                    self.saved = Some(WindowedPlacement {
                        style,
                        ex_style,
                        rect,
                    });

                    let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut info: MonitorInfo = std::mem::zeroed();
                    info.cb_size = size_of::<MonitorInfo>() as u32;
                    let (x, y, width, height) = if GetMonitorInfoW(monitor, &mut info) != 0 {
                        (
                            info.monitor.left,
                            info.monitor.top,
                            info.monitor.width(),
                            info.monitor.height(),
                        )
                    } else {
                        (rect.left, rect.top, rect.width(), rect.height())
                    };
                    // Sin bordes ni título: la ventana ocupa todo el monitor.
                    SetWindowLongW(self.hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE) as i32);
                    SetWindowLongW(
                        self.hwnd,
                        GWL_EXSTYLE,
                        (ex_style & !(WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME))
                            as i32,
                    );
                    SetWindowPos(
                        self.hwnd,
                        null_mut(),
                        x,
                        y,
                        width,
                        height,
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
                    );
                    SetForegroundWindow(self.hwnd);
                } else if let Some(saved) = self.saved.take() {
                    SetWindowLongW(self.hwnd, GWL_STYLE, saved.style as i32);
                    SetWindowLongW(self.hwnd, GWL_EXSTYLE, saved.ex_style as i32);
                    SetWindowPos(
                        self.hwnd,
                        null_mut(),
                        saved.rect.left,
                        saved.rect.top,
                        saved.rect.width(),
                        saved.rect.height(),
                        SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
                    );
                }
            }
            self.fullscreen = fullscreen;
        }

        /// Redimensiona el área de cliente (resolución en modo ventana).
        pub fn set_client_size(&mut self, width: u32, height: u32) {
            if self.hwnd.is_null() || self.fullscreen {
                return;
            }
            unsafe {
                let style = GetWindowLongW(self.hwnd, GWL_STYLE) as u32;
                let ex_style = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
                let mut rect = Rect {
                    left: 0,
                    top: 0,
                    right: width.max(1) as i32,
                    bottom: height.max(1) as i32,
                };
                AdjustWindowRectEx(&mut rect, style, 0, ex_style);
                SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    0,
                    0,
                    rect.width(),
                    rect.height(),
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                );
            }
        }

        /// Tamaño lógico del último framebuffer presentado.
        pub fn render_size(&self) -> (usize, usize) {
            RENDER_SIZE.with(|size| size.get())
        }

        pub fn present(&mut self, fb: &Framebuffer) {
            RENDER_SIZE.with(|size| size.set((fb.width(), fb.height())));
            if let Some(gpu) = &mut self.gpu {
                if gpu.present(fb) {
                    return;
                }
            }
            if self.hwnd.is_null() {
                return;
            }
            let width = fb.width() as i32;
            let height = fb.height() as i32;
            self.ensure_dib(width, height);
            let (client_w, client_h) = self.size();
            let Some(dib) = self.dib.as_mut() else {
                return;
            };
            let fit = fit_rect(
                (dib.width as u32, dib.height as u32),
                (client_w.max(1) as u32, client_h.max(1) as u32),
            );

            unsafe {
                // El formato del framebuffer (0x00RRGGBB) coincide con el layout
                // BGRA del DIB de 32 bits con BI_RGB (el byte alfa se ignora).
                std::ptr::copy_nonoverlapping(
                    fb.pixels().as_ptr(),
                    dib.bits as *mut u32,
                    fb.width() * fb.height(),
                );
                LAST_FRAME.with(|frame| frame.set((dib.memdc as isize, dib.width, dib.height)));

                let hdc = GetDC(self.hwnd);
                if hdc.is_null() {
                    return;
                }
                let client_w = client_w as i32;
                let client_h = client_h as i32;
                if client_w > 0 && client_h > 0 {
                    // Fondo negro detrás de la imagen: las barras del letterbox.
                    PatBlt(hdc, 0, 0, client_w, client_h, BLACKNESS);
                    if fit.width as i32 == dib.width && fit.height as i32 == dib.height {
                        BitBlt(
                            hdc,
                            fit.x,
                            fit.y,
                            fit.width as i32,
                            fit.height as i32,
                            dib.memdc,
                            0,
                            0,
                            SRCCOPY,
                        );
                    } else {
                        // HALFTONE: interpolación suave en vez de píxeles repetidos.
                        SetStretchBltMode(hdc, HALFTONE);
                        let mut previous: Point = std::mem::zeroed();
                        SetBrushOrgEx(hdc, 0, 0, &mut previous);
                        StretchBlt(
                            hdc,
                            fit.x,
                            fit.y,
                            fit.width as i32,
                            fit.height as i32,
                            dib.memdc,
                            0,
                            0,
                            dib.width,
                            dib.height,
                            SRCCOPY,
                        );
                    }
                }
                ReleaseDC(self.hwnd, hdc);
            }
        }

        /// Presenta el framebuffer junto a un lote de mallas 3D.
        pub fn present_scene(&mut self, fb: &Framebuffer, vertices: &[crate::gpu::GpuVertex]) {
            self.present_scene_with_overlays(fb, vertices, &[]);
        }

        /// Presenta el framebuffer y recorta las mallas 3D fuera de los paneles.
        pub fn present_scene_with_overlays(
            &mut self,
            fb: &Framebuffer,
            vertices: &[crate::gpu::GpuVertex],
            overlays: &[crate::gpu::OverlayRect],
        ) {
            RENDER_SIZE.with(|size| size.set((fb.width(), fb.height())));
            if let Some(gpu) = &mut self.gpu {
                if gpu.present_scene_with_overlays(fb, vertices, overlays) {
                    return;
                }
            }
            self.present(fb);
        }

        fn ensure_dib(&mut self, width: i32, height: i32) {
            if width <= 0 || height <= 0 {
                return;
            }
            if let Some(dib) = &self.dib {
                if dib.width == width && dib.height == height {
                    return;
                }
            }
            LAST_FRAME.with(|frame| frame.set((0, 0, 0)));
            self.dib = None;
            self.dib = Dib::create(width, height).ok();
        }

        pub fn is_open(&self) -> bool {
            !self.hwnd.is_null() && !CLOSED.with(|closed| closed.get())
        }

        pub fn size(&self) -> (usize, usize) {
            if self.hwnd.is_null() {
                return (0, 0);
            }
            unsafe {
                let mut rect: Rect = std::mem::zeroed();
                if GetClientRect(self.hwnd, &mut rect) == 0 {
                    return (0, 0);
                }
                (
                    (rect.right - rect.left).max(0) as usize,
                    (rect.bottom - rect.top).max(0) as usize,
                )
            }
        }

        pub fn set_title(&mut self, title: &str) {
            if self.hwnd.is_null() {
                return;
            }
            let title = wide(title);
            unsafe {
                SetWindowTextW(self.hwnd, title.as_ptr());
            }
        }

        pub fn close(&mut self) {
            if self.hwnd.is_null() {
                return;
            }
            unsafe {
                DestroyWindow(self.hwnd);
            }
            self.hwnd = null_mut();
            CLOSED.with(|closed| closed.set(true));
        }
    }

    impl Drop for PlatformWindow {
        fn drop(&mut self) {
            LAST_FRAME.with(|frame| frame.set((0, 0, 0)));
            self.dib = None;
            if !self.hwnd.is_null() {
                unsafe {
                    DestroyWindow(self.hwnd);
                }
                self.hwnd = null_mut();
            }
        }
    }

    #[cfg(test)]
    mod layout_tests {
        use super::*;

        // Las estructuras de FFI tienen que coincidir con el layout de Win32:
        // un tamaño distinto haría que la API escriba fuera del buffer.
        #[test]
        fn ffi_structs_have_windows_layout() {
            assert_eq!(size_of::<Rect>(), 16);
            assert_eq!(size_of::<MonitorInfo>(), 40);
            assert_eq!(size_of::<DevModeW>(), 220, "DEVMODEW mide 220 bytes");
        }

        // EnumDisplaySettings llena dmPelsWidth/dmPelsHeight en estos offsets;
        // leerlos mal daría resoluciones basura en el menú de pantalla.
        #[test]
        fn dev_mode_pels_fields_sit_at_expected_offsets() {
            let mode = DevModeW::zeroed();
            let base = &mode as *const DevModeW as usize;
            let width = &mode.pels_width as *const u32 as usize;
            let height = &mode.pels_height as *const u32 as usize;
            assert_eq!(width - base, 172, "dmPelsWidth");
            assert_eq!(height - base, 176, "dmPelsHeight");
        }
    }
}

#[cfg(not(windows))]
mod platform {
    //! Fallback compilable para plataformas sin Win32.

    use std::io;

    use crate::framebuffer::Framebuffer;

    use super::InputEvent;

    /// Stub de ventana: no hay backend nativo fuera de Windows.
    pub struct PlatformWindow;

    impl PlatformWindow {
        pub fn open(_width: u32, _height: u32, _title: &str) -> io::Result<PlatformWindow> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "la ventana nativa solo está implementada para Windows",
            ))
        }

        pub fn poll_events(&mut self) -> Vec<InputEvent> {
            Vec::new()
        }

        pub fn present(&mut self, _fb: &Framebuffer) {}

        /// Sin GPU en esta plataforma.
        pub fn gpu_active(&self) -> bool {
            false
        }

        /// Sin GPU en esta plataforma: no hay nada que activar.
        pub fn enable_gpu(&mut self) {}

        /// Sin GPU no hay post en shader: el camino de software lo hace.
        pub fn set_post(&mut self, _params: crate::gpu::GpuPostParams) {}

        pub fn present_scene(&mut self, _fb: &Framebuffer, _vertices: &[crate::gpu::GpuVertex]) {}

        pub fn present_scene_with_overlays(
            &mut self,
            _fb: &Framebuffer,
            _vertices: &[crate::gpu::GpuVertex],
            _overlays: &[crate::gpu::OverlayRect],
        ) {
        }

        /// Sin ventana nativa en esta plataforma.
        pub fn hwnd(&self) -> isize {
            0
        }

        pub fn is_open(&self) -> bool {
            false
        }

        pub fn size(&self) -> (usize, usize) {
            (0, 0)
        }

        /// Sin framebuffer presentado no hay tamaño lógico.
        pub fn render_size(&self) -> (usize, usize) {
            (0, 0)
        }

        pub fn set_fullscreen(&mut self, _fullscreen: bool) {}

        pub fn is_fullscreen(&self) -> bool {
            false
        }

        pub fn toggle_fullscreen(&mut self) -> bool {
            false
        }

        pub fn available_resolutions(&self) -> Vec<(u32, u32)> {
            Vec::new()
        }

        pub fn desktop_size(&self) -> (u32, u32) {
            (0, 0)
        }

        pub fn set_client_size(&mut self, _width: u32, _height: u32) {}

        pub fn set_title(&mut self, _title: &str) {}

        pub fn close(&mut self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_mapping_covers_common_keys() {
        assert_eq!(Key::from_vk(0x41), Key::A);
        assert_eq!(Key::from_vk(0x5A), Key::Z);
        assert_eq!(Key::from_vk(0x30), Key::Num0);
        assert_eq!(Key::from_vk(0x25), Key::Left);
        assert_eq!(Key::from_vk(0x1B), Key::Escape);
        assert_eq!(Key::from_vk(0x20), Key::Space);
        assert_eq!(Key::from_vk(0x70), Key::F1);
        assert_eq!(Key::from_vk(0x99), Key::Other(0x99));
    }

    #[test]
    fn mouse_position_sign_extends_coordinates() {
        let lparam = 100isize | (50isize << 16);
        assert_eq!(mouse_position(lparam), (100, 50));

        let x = (-5i16) as u16 as isize;
        let y = (-50i16) as u16 as isize;
        assert_eq!(mouse_position(x | (y << 16)), (-5, -50));
    }

    #[test]
    fn resize_size_decodes_lparam() {
        let lparam = 1280isize | (720isize << 16);
        assert_eq!(size_from_lparam(lparam), (1280, 720));
    }

    #[test]
    fn input_events_are_copyable() {
        let event = InputEvent::MouseDown {
            button: MouseButton::Left,
            x: 3,
            y: 4,
        };
        let copy = event;
        assert_eq!(event, copy);
        assert_ne!(event, InputEvent::Close);
    }
}
