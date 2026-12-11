//! Backend de reproducción.
//!
//! En Windows usa Win32 `waveOut` (winmm) por FFI directa, sin crates: PCM
//! 16-bit mono, tres buffers preparados y `waveOutWrite` no bloqueante. En el
//! resto de las plataformas compila un stub que no abre dispositivo.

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
    //! Fallback compilable para plataformas sin Win32.

    use crate::mixer::Mixer;

    /// Stub sin dispositivo: `open` siempre falla y `pump` no hace nada.
    #[allow(dead_code)]
    pub(crate) struct Backend;

    impl Backend {
        pub(crate) fn open(_sample_rate: u32) -> Result<Self, String> {
            Err("la salida de audio Win32 solo está implementada para Windows".to_string())
        }

        pub(crate) fn pump(&mut self, _mixer: &mut Mixer) {}
    }
}

pub(crate) use platform::Backend;
