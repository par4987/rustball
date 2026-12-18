//! Backend de reproducción.
//!
//! En Windows usa Win32 `waveOut` (winmm) por FFI directa, sin crates: PCM
//! 16-bit mono, tres buffers preparados y `waveOutWrite` no bloqueante. En
//! Linux usa ALSA cargada con `dlopen` (`libasound.so.2`), también por FFI
//! directa: no hace falta tener los headers de ALSA para compilar.

/// Frames por buffer: ~23 ms a 44,1 kHz.
pub(crate) const BLOCK_FRAMES: usize = 1024;

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null_mut;

    use crate::mixer::Mixer;

    use super::BLOCK_FRAMES;

    /// Buffers en cola (triple buffering).
    const BLOCK_COUNT: usize = 3;

    type Hwaveout = *mut c_void;
    type MmResult = u32;

    const WAVE_MAPPER: u32 = 0xFFFF_FFFF;
    const CALLBACK_NULL: u32 = 0;
    const WAVE_FORMAT_PCM: u16 = 1;
    const MMSYSERR_NOERROR: u32 = 0;
    const WHDR_DONE: u32 = 0x0000_0001;
    const WHDR_INQUEUE: u32 = 0x0000_0010;

    /// `WAVEFORMATEX` de Win32.
    #[repr(C)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    /// `WAVEHDR` de Win32.
    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    impl WaveHdr {
        fn zeroed() -> Self {
            Self {
                lp_data: null_mut(),
                dw_buffer_length: 0,
                dw_bytes_recorded: 0,
                dw_user: 0,
                dw_flags: 0,
                dw_loops: 0,
                lp_next: null_mut(),
                reserved: 0,
            }
        }
    }

    #[link(name = "winmm")]
    extern "system" {
        fn waveOutOpen(
            handle: *mut Hwaveout,
            device: u32,
            format: *const WaveFormatEx,
            callback: usize,
            instance: usize,
            flags: u32,
        ) -> MmResult;
        fn waveOutPrepareHeader(handle: Hwaveout, header: *mut WaveHdr, size: u32) -> MmResult;
        fn waveOutUnprepareHeader(handle: Hwaveout, header: *mut WaveHdr, size: u32) -> MmResult;
        fn waveOutWrite(handle: Hwaveout, header: *mut WaveHdr, size: u32) -> MmResult;
        fn waveOutReset(handle: Hwaveout) -> MmResult;
        fn waveOutClose(handle: Hwaveout) -> MmResult;
        fn waveOutGetNumDevs() -> u32;
    }

    /// Un buffer PCM con su cabecera `WAVEHDR` preparada.
    ///
    /// La cabecera vive en un `Box` y las muestras en un `Vec` de tamaño fijo:
    /// ambas direcciones quedan estables mientras el dispositivo las usa.
    struct WaveBlock {
        header: Box<WaveHdr>,
        data: Vec<i16>,
    }

    impl WaveBlock {
        fn new() -> Self {
            let mut data = vec![0i16; BLOCK_FRAMES];
            let mut header = Box::new(WaveHdr::zeroed());
            // El puntero debe quedar fijado antes de preparar la cabecera; el
            // `Vec` nunca cambia de tamaño, así que la dirección es estable.
            header.lp_data = data.as_mut_ptr() as *mut u8;
            header.dw_buffer_length = (data.len() * size_of::<i16>()) as u32;
            Self { header, data }
        }
    }

    /// Salida de audio Win32 por `waveOut` con triple buffering.
    pub(crate) struct Backend {
        handle: Hwaveout,
        blocks: Vec<WaveBlock>,
    }

    impl Backend {
        pub(crate) fn open(sample_rate: u32) -> Result<Self, String> {
            unsafe {
                if waveOutGetNumDevs() == 0 {
                    return Err("no hay dispositivos de audio disponibles".to_string());
                }
                let format = WaveFormatEx {
                    w_format_tag: WAVE_FORMAT_PCM,
                    n_channels: 1,
                    n_samples_per_sec: sample_rate,
                    n_avg_bytes_per_sec: sample_rate * 2,
                    n_block_align: 2,
                    w_bits_per_sample: 16,
                    cb_size: 0,
                };
                let mut handle: Hwaveout = null_mut();
                let result = waveOutOpen(&mut handle, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL);
                if result != MMSYSERR_NOERROR {
                    return Err(format!("waveOutOpen falló (código {result})"));
                }
                let mut backend = Backend {
                    handle,
                    blocks: (0..BLOCK_COUNT).map(|_| WaveBlock::new()).collect(),
                };
                for block in &mut backend.blocks {
                    let result = waveOutPrepareHeader(
                        backend.handle,
                        block.header.as_mut(),
                        size_of::<WaveHdr>() as u32,
                    );
                    if result != MMSYSERR_NOERROR {
                        // El Drop de `backend` limpia lo ya preparado y cierra.
                        return Err(format!("waveOutPrepareHeader falló (código {result})"));
                    }
                }
                Ok(backend)
            }
        }

        /// Rellena los buffers terminados y los vuelve a encolar.
        pub(crate) fn pump(&mut self, mixer: &mut Mixer) {
            if !mixer.is_active() {
                return;
            }
            for block in &mut self.blocks {
                // WHDR_INQUEUE se limpia cuando el dispositivo termina el buffer.
                if block.header.dw_flags & WHDR_INQUEUE != 0 {
                    continue;
                }
                mixer.mix_into(&mut block.data);
                block.header.dw_buffer_length = (block.data.len() * size_of::<i16>()) as u32;
                block.header.dw_bytes_recorded = 0;
                block.header.dw_flags &= !WHDR_DONE;
                unsafe {
                    waveOutWrite(
                        self.handle,
                        block.header.as_mut(),
                        size_of::<WaveHdr>() as u32,
                    );
                }
            }
        }
    }

    impl Drop for Backend {
        fn drop(&mut self) {
            unsafe {
                if self.handle.is_null() {
                    return;
                }
                // Corta lo que esté sonando y recupera todos los buffers.
                waveOutReset(self.handle);
                for block in &mut self.blocks {
                    waveOutUnprepareHeader(
                        self.handle,
                        block.header.as_mut(),
                        size_of::<WaveHdr>() as u32,
                    );
                }
                waveOutClose(self.handle);
                self.handle = null_mut();
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    //! Salida de audio en Linux por ALSA, cargada con `dlopen`.
    //!
    //! `libasound.so.2` se resuelve en runtime (no hay headers en el build) y
    //! solo se piden las funciones que se usan. El dispositivo se abre en modo
    //! no bloqueante: si el buffer de ALSA está lleno, el bloque queda pendiente
    //! para el próximo `pump` en vez de frenar el bucle del juego, igual que el
    //! triple buffering de `waveOut` en Windows.

    use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
    use std::ptr::null_mut;

    use crate::mixer::Mixer;

    use super::BLOCK_FRAMES;

    const RTLD_NOW: c_int = 2;
    const SND_PCM_STREAM_PLAYBACK: c_int = 0;
    const SND_PCM_FORMAT_S16_LE: c_int = 2;
    const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;
    const SND_PCM_NONBLOCK: c_int = 1;
    /// Latencia pedida a ALSA: ~70 ms (tres bloques de ~23 ms a 44,1 kHz).
    const LATENCY_US: c_uint = 70_000;
    /// `EAGAIN`: el buffer de ALSA está lleno; se reintenta en el próximo pump.
    const EAGAIN: c_long = 11;

    extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    type SndPcm = *mut c_void;

    type PcmOpen = unsafe extern "C" fn(*mut SndPcm, *const c_char, c_int, c_int) -> c_int;
    type PcmSetParams =
        unsafe extern "C" fn(SndPcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
    type PcmWritei = unsafe extern "C" fn(SndPcm, *const c_void, c_ulong) -> c_long;
    type PcmRecover = unsafe extern "C" fn(SndPcm, c_int, c_int) -> c_int;
    type PcmDrain = unsafe extern "C" fn(SndPcm) -> c_int;
    type PcmClose = unsafe extern "C" fn(SndPcm) -> c_int;
    type StrError = unsafe extern "C" fn(c_int) -> *const c_char;

    /// API mínima de ALSA resuelta en runtime.
    struct Alsa {
        handle: *mut c_void,
        open: PcmOpen,
        set_params: PcmSetParams,
        writei: PcmWritei,
        recover: PcmRecover,
        drain: PcmDrain,
        close: PcmClose,
        strerror: StrError,
    }

    impl Alsa {
        /// Carga `libasound.so.2`; `None` si no está instalada.
        fn load() -> Option<Alsa> {
            unsafe {
                let handle = dlopen(b"libasound.so.2\0".as_ptr() as *const c_char, RTLD_NOW);
                if handle.is_null() {
                    return None;
                }
                macro_rules! symbol {
                    ($name:literal, $ty:ty) => {{
                        let pointer =
                            dlsym(handle, concat!($name, "\0").as_ptr() as *const c_char);
                        if pointer.is_null() {
                            dlclose(handle);
                            return None;
                        }
                        std::mem::transmute::<*mut c_void, $ty>(pointer)
                    }};
                }
                Some(Alsa {
                    handle,
                    open: symbol!("snd_pcm_open", PcmOpen),
                    set_params: symbol!("snd_pcm_set_params", PcmSetParams),
                    writei: symbol!("snd_pcm_writei", PcmWritei),
                    recover: symbol!("snd_pcm_recover", PcmRecover),
                    drain: symbol!("snd_pcm_drain", PcmDrain),
                    close: symbol!("snd_pcm_close", PcmClose),
                    strerror: symbol!("snd_strerror", StrError),
                })
            }
        }

        /// Texto del error de ALSA para un código negativo.
        fn error_text(&self, code: c_int) -> String {
            unsafe {
                let message = (self.strerror)(code);
                if message.is_null() {
                    format!("código {code}")
                } else {
                    std::ffi::CStr::from_ptr(message)
                        .to_string_lossy()
                        .into_owned()
                }
            }
        }
    }

    impl Drop for Alsa {
        fn drop(&mut self) {
            unsafe {
                if !self.handle.is_null() {
                    dlclose(self.handle);
                    self.handle = null_mut();
                }
            }
        }
    }

    /// Salida ALSA en modo no bloqueante.
    pub(crate) struct Backend {
        alsa: Alsa,
        pcm: SndPcm,
        /// Bloque mezclado listo para escribir.
        scratch: Vec<i16>,
        /// Frames del scratch que no entraron en ALSA y esperan al próximo pump.
        pending: usize,
    }

    impl Backend {
        pub(crate) fn open(sample_rate: u32) -> Result<Self, String> {
            let alsa = Alsa::load().ok_or_else(|| {
                "no se pudo cargar libasound.so.2 (¿falta ALSA?)".to_string()
            })?;
            unsafe {
                let mut pcm: SndPcm = null_mut();
                let result = (alsa.open)(
                    &mut pcm,
                    b"default\0".as_ptr() as *const c_char,
                    SND_PCM_STREAM_PLAYBACK,
                    SND_PCM_NONBLOCK,
                );
                if result != 0 {
                    return Err(format!("snd_pcm_open falló: {}", alsa.error_text(result)));
                }
                let result = (alsa.set_params)(
                    pcm,
                    SND_PCM_FORMAT_S16_LE,
                    SND_PCM_ACCESS_RW_INTERLEAVED,
                    1,
                    sample_rate,
                    1,
                    LATENCY_US,
                );
                if result != 0 {
                    let message = alsa.error_text(result);
                    (alsa.close)(pcm);
                    return Err(format!("snd_pcm_set_params falló: {message}"));
                }
                Ok(Backend {
                    alsa,
                    pcm,
                    scratch: vec![0i16; BLOCK_FRAMES],
                    pending: 0,
                })
            }
        }

        /// Mezcla el próximo bloque y lo escribe en ALSA si hay lugar.
        pub(crate) fn pump(&mut self, mixer: &mut Mixer) {
            if !mixer.is_active() {
                return;
            }
            if self.pending == 0 {
                mixer.mix_into(&mut self.scratch);
                self.pending = self.scratch.len();
            }
            while self.pending > 0 {
                let offset = self.scratch.len() - self.pending;
                let written = unsafe {
                    (self.alsa.writei)(
                        self.pcm,
                        self.scratch[offset..].as_ptr() as *const c_void,
                        self.pending as c_ulong,
                    )
                };
                if written > 0 {
                    self.pending -= written as usize;
                } else if written == -EAGAIN {
                    break;
                } else {
                    // Underrun u otro error: se recupera y se descarta el resto.
                    unsafe { (self.alsa.recover)(self.pcm, written as c_int, 1) };
                    self.pending = 0;
                    break;
                }
            }
        }
    }

    impl Drop for Backend {
        fn drop(&mut self) {
            unsafe {
                if !self.pcm.is_null() {
                    (self.alsa.drain)(self.pcm);
                    (self.alsa.close)(self.pcm);
                    self.pcm = null_mut();
                }
            }
        }
    }
}

pub(crate) use platform::Backend;
