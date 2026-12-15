//! Codificación y decodificación WAV PCM 16-bit en memoria.
//!
//! La codificación no se usa para reproducir (el backend escribe PCM crudo en
//! `waveOut`), pero permite volcar cualquier síntesis a un archivo escuchable.
//! La decodificación la usa la capa de voz para leer el WAV que devuelven los
//! motores TTS externos (Piper o SAPI).

/// Convierte muestras mono en `[-1, 1]` a un WAV PCM 16-bit.
pub fn encode_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let sample_rate = sample_rate.max(1);
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // tamaño de fmt
    out.extend_from_slice(&1u16.to_le_bytes()); // WAVE_FORMAT_PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // bytes por segundo
    out.extend_from_slice(&2u16.to_le_bytes()); // alineación de bloque
    out.extend_from_slice(&16u16.to_le_bytes()); // bits por muestra
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// WAV decodificado a muestras mono en `[-1, 1]`.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedWav {
    /// Muestras mono en `[-1, 1]`.
    pub samples: Vec<f32>,
    /// Frecuencia de muestreo declarada en la cabecera.
    pub sample_rate: u32,
}

/// Decodifica un WAV PCM 16-bit (mono o estéreo) en memoria.
///
/// Devuelve `None` si el archivo no es un WAV PCM válido: cabecera rota, otro
/// formato de compresión o un bloque `data` que no tiene muestras.
pub fn decode_wav(bytes: &[u8]) -> Option<DecodedWav> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut sample_rate = None;
    let mut channels = None;
    let mut bits = None;
    let mut data: Option<&[u8]> = None;
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let len = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        let body_start = offset + 8;
        let body_end = body_start.checked_add(len)?;
        if body_end > bytes.len() {
            // Algunos escritores redondean el tamaño del último chunk: se corta
            // al final disponible en vez de rechazar todo el archivo.
            if id == b"data" {
                data = Some(&bytes[body_start..]);
                break;
            }
            return None;
        }
        match id {
            b"fmt " if len >= 16 => {
                let format = u16::from_le_bytes(bytes[body_start..body_start + 2].try_into().ok()?);
                if format != 1 {
                    return None; // WAVE_FORMAT_PCM solamente
                }
                channels = Some(u16::from_le_bytes(
                    bytes[body_start + 2..body_start + 4].try_into().ok()?,
                ));
                sample_rate = Some(u32::from_le_bytes(
                    bytes[body_start + 4..body_start + 8].try_into().ok()?,
                ));
                bits = Some(u16::from_le_bytes(
                    bytes[body_start + 14..body_start + 16].try_into().ok()?,
                ));
            }
            b"data" => data = Some(&bytes[body_start..body_end]),
            _ => {}
        }
        // Los chunks se alinean a 2 bytes.
        offset = body_end + (len & 1);
    }
    let sample_rate = sample_rate?.max(1);
    let channels = channels?;
    let bits = bits?;
    let data = data?;
    if channels == 0 || bits != 16 || data.len() < 2 {
        return None;
    }
    let channels = channels as usize;
    let frames = data.len() / (2 * channels);
    let mut samples = Vec::with_capacity(frames);
    for frame in 0..frames {
        let mut acc = 0i32;
        for channel in 0..channels {
            let index = (frame * channels + channel) * 2;
            acc += i16::from_le_bytes([data[index], data[index + 1]]) as i32;
        }
        samples.push(acc as f32 / channels as f32 / i16::MAX as f32);
    }
    Some(DecodedWav {
        samples,
        sample_rate,
    })
}

/// Convierte PCM 16-bit little-endian mono a muestras en `[-1, 1]`.
///
/// Es el formato que devuelve Piper con `--output-raw`.
pub fn pcm16le_to_f32(bytes: &[u8]) -> Vec<f32> {
    let mut samples = Vec::with_capacity(bytes.len() / 2);
    let mut index = 0;
    while index + 1 < bytes.len() {
        samples.push(i16::from_le_bytes([bytes[index], bytes[index + 1]]) as f32 / i16::MAX as f32);
        index += 2;
    }
    samples
}

/// Remuestrea por interpolación lineal de `from` a `to` Hz.
///
/// Suficiente para adaptar la salida de un modelo TTS (por ejemplo 22 050 Hz)
/// a la frecuencia del motor (44 100 Hz). Misma frecuencia devuelve una copia.
pub fn resample_linear(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    let from = from.max(1);
    let to = to.max(1);
    if samples.is_empty() || from == to {
        return samples.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = ((samples.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let position = i as f64 * ratio;
        let index = position.floor() as usize;
        let frac = (position - index as f64) as f32;
        let a = samples[index.min(samples.len() - 1)];
        let b = samples[(index + 1).min(samples.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_is_well_formed() {
        let wav = encode_wav(&[0.0, 0.5, -0.5], 44_100);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + 3 * 2);
        let riff_len = u32::from_le_bytes(wav[4..8].try_into().unwrap());
        assert_eq!(riff_len as usize, wav.len() - 8);
        let sample_rate = u32::from_le_bytes(wav[24..28].try_into().unwrap());
        assert_eq!(sample_rate, 44_100);
        let data_len = u32::from_le_bytes(wav[40..44].try_into().unwrap());
        assert_eq!(data_len as usize, 3 * 2);
    }

    #[test]
    fn samples_are_clamped_and_encoded() {
        let wav = encode_wav(&[2.0, -2.0], 8_000);
        let first = i16::from_le_bytes([wav[44], wav[45]]);
        let second = i16::from_le_bytes([wav[46], wav[47]]);
        assert_eq!(first, i16::MAX);
        assert_eq!(second, -i16::MAX);
    }

    #[test]
    fn encoded_wav_round_trips() {
        let samples = vec![0.0, 0.25, -0.5, 0.75, -1.0];
        let decoded = decode_wav(&encode_wav(&samples, 22_050)).expect("WAV válido");
        assert_eq!(decoded.sample_rate, 22_050);
        assert_eq!(decoded.samples.len(), samples.len());
        for (a, b) in decoded.samples.iter().zip(samples.iter()) {
            assert!((a - b).abs() < 1e-4, "{a} != {b}");
        }
    }

    #[test]
    fn stereo_wav_is_downmixed_to_mono() {
        // Dos frames estéreo: (0.5, 0.5) y (-0.5, -0.5).
        let wav = encode_wav(&[0.5, 0.5, -0.5, -0.5], 8_000);
        let mut stereo = wav.clone();
        stereo[22..24].copy_from_slice(&2u16.to_le_bytes()); // canales = 2
        stereo[28..32].copy_from_slice(&(8_000u32 * 4).to_le_bytes()); // byte rate
        stereo[32..34].copy_from_slice(&4u16.to_le_bytes()); // block align
        let decoded = decode_wav(&stereo).expect("WAV estéreo válido");
        assert_eq!(decoded.samples.len(), 2);
        assert!((decoded.samples[0] - 0.5).abs() < 1e-4);
        assert!((decoded.samples[1] + 0.5).abs() < 1e-4);
    }

    #[test]
    fn invalid_wavs_are_rejected() {
        assert!(decode_wav(&[]).is_none());
        assert!(decode_wav(b"not a wav at all").is_none());
        let mut truncated = encode_wav(&[0.1, 0.2], 8_000);
        truncated.truncate(20);
        assert!(decode_wav(&truncated).is_none());
        // Formato comprimido (no PCM).
        let mut compressed = encode_wav(&[0.1, 0.2], 8_000);
        compressed[20..22].copy_from_slice(&3u16.to_le_bytes());
        assert!(decode_wav(&compressed).is_none());
    }

    #[test]
    fn pcm16_conversion_is_symmetric() {
        let samples = [0.0f32, 0.5, -0.5, 1.0];
        let mut bytes = Vec::new();
        for sample in samples {
            bytes.extend_from_slice(&((sample * i16::MAX as f32) as i16).to_le_bytes());
        }
        let decoded = pcm16le_to_f32(&bytes);
        assert_eq!(decoded.len(), samples.len());
        for (a, b) in decoded.iter().zip(samples.iter()) {
            assert!((a - b).abs() < 1e-3, "{a} != {b}");
        }
        // Bytes impares: se ignora el último byte suelto.
        assert_eq!(pcm16le_to_f32(&[0, 0, 7]).len(), 1);
    }

    #[test]
    fn resampling_keeps_shape_and_scales_length() {
        let constant = vec![0.4f32; 100];
        assert_eq!(resample_linear(&constant, 22_050, 22_050), constant);
        let doubled = resample_linear(&constant, 22_050, 44_100);
        assert_eq!(doubled.len(), 200);
        for sample in doubled {
            assert!((sample - 0.4).abs() < 1e-5);
        }
        let halved = resample_linear(&constant, 44_100, 22_050);
        assert_eq!(halved.len(), 50);
        assert!(resample_linear(&[], 44_100, 22_050).is_empty());
    }

    #[test]
    fn resampling_preserves_a_ramp() {
        let ramp: Vec<f32> = (0..10).map(|i| i as f32 / 9.0).collect();
        let up = resample_linear(&ramp, 10, 20);
        assert_eq!(up.len(), 20);
        assert!((up[0] - 0.0).abs() < 1e-5);
        assert!((up[up.len() - 1] - 1.0).abs() < 1e-5);
        for pair in up.windows(2) {
            assert!(pair[1] >= pair[0], "la rampa dejó de ser monótona");
        }
    }
}
