# TTS local del relato (Piper + voz es_AR)

Instalación local de [Piper TTS](https://github.com/rhasspy/piper) para Windows con
una voz en español de Argentina, usada por `rb-audio` para darle voz al relato del
partido. Todo corre en CPU y offline una vez descargado.

Estado: **verificado en esta máquina** (15/12/2026). El binario (`piper/`), el
modelo (`.onnx`) y `muestra.wav` no se versionan (`tools/tts/.gitignore:3-5`):
en un checkout limpio se bajan con `python tools\tts\download_tts.py` y no
existen hasta correrlo.

## Versión de Piper

- Release: **`2023.11.14-2`** (la última de `rhasspy/piper` en GitHub).
- Artefacto: `piper_windows_amd64.zip` (Windows amd64).
- Fuente: <https://github.com/rhasspy/piper/releases/tag/2023.11.14-2>
- SHA-256 del zip: `f3c58906402b24f3a96d92145f58acba6d86c9b5db896d207f78dc80811efcea`
- El zip trae `piper.exe`, `onnxruntime.dll`, `piper_phonemize.dll`,
  `espeak-ng.dll`, `libtashkeel_model.ort` y `espeak-ng-data/`.

## Voz elegida

**`es_AR-daniela-high`** — español de Argentina, calidad *high*, 1 hablante,
22.050 Hz.

- Catálogo: <https://huggingface.co/rhasspy/piper-voices>
  (`voices.json` lista 193 voces, 9 en español).
- Se eligió por la preferencia `es_AR` > otra latinoamericana > `es_ES`: es la
  **única voz `es_AR`** del catálogo. Alternativas latinoamericanas:
  `es_MX-claude-high` (63 MB), `es_MX-ald-medium`, `es_MX-ald-x_low`.
- Es una voz femenina, entrenada por [larcanio](https://huggingface.co/larcanio/piper-voices)
  sobre el dataset [OpenSLR 61](https://www.openslr.org/61/) y fine-tuneada
  desde la voz inglesa `lessac` (high).

### Licencia y atribución

- **Piper (motor):** MIT (`rhasspy/piper`). El zip de Windows además incluye
  **espeak-ng** para fonemización, que es **GPLv3**.
- **Modelo de voz:** **CC BY-SA 4.0** (Attribution-ShareAlike 4.0 International)
  según su `MODEL_CARD` (dataset OpenSLR 61). Atribución: voz *daniela* (`es_AR`),
  entrenada por *larcanio/piper-voices*; datos de *OpenSLR 61*.
- El `MODEL_CARD` original quedó guardado en `models/es_AR-daniela-high.MODEL_CARD`.
- El binario y el modelo **no se versionan** (ver `.gitignore`): se bajan con
  `download_tts.py`.

## Rutas

```text
tools/tts/
  piper/piper.exe                       binario (37,0 MB extraídos, 361 archivos)
  models/es_AR-daniela-high.onnx        modelo (114.199.011 bytes ≈ 108,9 MiB)
  models/es_AR-daniela-high.onnx.json   config del modelo (7.248 bytes)
  models/es_AR-daniela-high.MODEL_CARD  licencia/atribución (353 bytes)
  muestra.wav                          muestra sintetizada
  download_tts.py                      descarga verificada (tamaño + hash)
  synthesize_sample.py                 regenera muestra.wav
```

`rb-audio` busca el binario en `RUSTBALL_PIPER_BIN` y el modelo en
`RUSTBALL_PIPER_MODEL` (esas variables tienen prioridad), después `piper` en
`PATH` (sólo el binario), después `%LOCALAPPDATA%\rustball\tts` y después, en
este orden, los subdirectorios del proyecto `tools\tts` (layout del repo),
`assets\tts`, `tts` y `tools\piper` (legado), relativos al ejecutable y al
directorio actual y a sus ancestros (`PIPER_SUBDIRS`,
`crates/rb-audio/src/voice.rs:2627`; resolución en `piper_dirs`, `:2705`). Esta
instalación vive en `tools\tts`, que es el primer subdirectorio que se prueba,
así que las variables de entorno son opcionales dentro del repo y sirven para
apuntar a otra ruta.

## Variables de entorno

```powershell
$env:RUSTBALL_PIPER_BIN   = "F:\Projects\rustball\tools\tts\piper\piper.exe"
$env:RUSTBALL_PIPER_MODEL = "F:\Projects\rustball\tools\tts\models\es_AR-daniela-high.onnx"
$env:RUSTBALL_TTS        = "piper"   # opcional: "auto" (por defecto), "piper", "sapi" u "off"
```

## Ejemplo de uso

Sintetizar una frase a WAV desde PowerShell 7 (el pipe manda UTF-8):

```powershell
"¡Gol del equipo local en el último minuto!" |
  .\tools\tts\piper\piper.exe --model .\tools\tts\models\es_AR-daniela-high.onnx --output_file gol.wav
```

O regenerar la muestra incluida (maneja UTF-8 y valida el WAV):

```powershell
python tools\tts\synthesize_sample.py
```

Probar la integración con `rb-audio` (detección + síntesis, escribe el clip en
`%TEMP%\rustball_voice_demo.wav`):

```powershell
cargo run -p rb-audio --example voice_demo --offline
```

## Descargas y verificación

| Archivo | Tamaño | Hash |
|---|---:|---|
| `piper_windows_amd64.zip` | 22.477.236 B | sha256 `f3c58906…11efcea` |
| `es_AR-daniela-high.onnx` | 114.199.011 B | md5 `e373fb657c93877dbc438badeadff4cb` |
| `es_AR-daniela-high.onnx.json` | 7.248 B | md5 `b68d699a1779d98ee94c0cd9a08ba95b` |
| `MODEL_CARD` | 353 B | md5 `1e357c5feb1d21ab92edad22503244ac` |
| `muestra.wav` | 101.024 B | WAV PCM mono 16 bits 22.050 Hz, 50.490 frames (2,290 s) |

- `muestra.wav` se validó con el módulo `wave` de Python y se regeneró sin
  errores; la frase completa `"¡Gol del equipo local en el último minuto!"`.
- `voice_demo` con las variables de arriba imprimió:
  `motor de voz: Piper`, `disponible: true` y un clip de 173.703 muestras a
  44.100 Hz (el modelo es de 22.050 Hz y `rb-audio` lo remuestrea).
- `piper.exe --output-raw` (el modo que usa `rb-audio`) también funciona
  invocado desde el directorio del repo.

## Reinstalar

```powershell
python tools\tts\download_tts.py
```

Descarga con `urllib`, verifica tamaño y hash de cada archivo, extrae el zip
(quitando el directorio raíz `piper/`) y no vuelve a bajar lo que ya coincide.
