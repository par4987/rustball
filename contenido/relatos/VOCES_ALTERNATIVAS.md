# Voces alternativas para el relato

Sí se pueden generar otras voces sin tocar el juego. El motor de voz actual
(`rb-audio/src/voice.rs`) ya invoca a Piper con `--model` y `--output-raw`, así
que acepta cualquier modelo Piper compatible. Se probaron voces alternativas y
se dejaron muestras en `contenido/relatos/muestras/voces_alt/`.

## 1. Otras voces Piper ya entrenadas

El catálogo `rhasspy/piper-voices` tiene 193 voces, 9 en español. Se probaron
estas para las mismas dos frases del paquete (`gol` y `contexto`):

| Voz | Calidad | Hablantes | Tamaño | Licencia | Tono F0 aprox. | ¿Corre con el `piper.exe` actual (2023.11)? |
|---|---|---:|---:|---|---:|---|
| `es_AR-daniela-high` (actual) | high | 1 | 114,2 MB | CC BY-SA 4.0 (OpenSLR 61) | 187 Hz | Sí |
| `es_MX-claude-high` | high | 1 | 63,1 MB | Apache-2.0 | 197 Hz | **Sí** |
| `es_MX-ald-medium` | medium | 1 | 63,2 MB | Unlicense | 155 Hz | No: requiere Piper ≥ 1.5 |
| `es_ES-davefx-medium` | medium | 1 | 63,2 MB | CC0 | 135 Hz | No: requiere Piper ≥ 1.5 |

Resto del catálogo español (no descargado):

- `es_ES-sharvard-medium` (2 hablantes, CC BY 3.0) — permitiría dos timbres con
  un solo archivo usando `--speaker 0` / `--speaker 1`, pero también pide Piper
  nuevo y el acento es de España.
- `es_ES-carlfm-x_low` (dominio público, 28 MB) y `es_MX-ald-x_low` (21 MB):
  calidad mínima, solo para pruebas rápidas.
- `es_ES-mls_10246-low` y `es_ES-mls_9972-low` (CC BY 4.0, OpenSLR 94).

**Conclusión práctica:** `es_MX-claude-high` es la única alternativa lista para
usar hoy sin actualizar el binario. Se cambia apuntando
`RUSTBALL_PIPER_MODEL` a ese `.onnx` (no hace falta recompilar). Si se dejan
varios modelos en `tools/tts/models`, `pick_model` prefiere alfabéticamente
`es_AR-...`, así que para elegir otro conviene usar la variable de entorno o
dejar un solo modelo en la carpeta.

### Por qué falló `es_MX-ald-medium` / `es_ES-davefx-medium` con el binario actual

El `piper.exe` 2023.11.14-2 falla con:

```text
"aɪ" is not a single codepoint (ids=161,)
```

Los modelos nuevos requieren Piper ≥ 1.5 (`MODEL_CARD`). Se generaron sus
muestras con `piper-tts 1.9.2` (OHF-Voice/piper1-gpl, rueda de Windows para
Python), instalado solo en `%TEMP%\opencode\piper_new`, fuera del repo. Para
integrarlos en el juego habría que conseguir un binario Piper nuevo o invocar
el paquete Python; hoy `rb-audio` llama a un ejecutable `piper`.

### Reproducir

Con el binario actual y una voz compatible:

```powershell
"¡Goooool de Río Plate! Se viene abajo el estadio, dos a uno." |
  .\tools\tts\piper\piper.exe `
    --model "$env:TEMP\opencode\voces_alt\es_MX-claude-high.onnx" `
    --output_file gol.wav
```

Con Piper 1.9.2 (entorno Python temporal):

```powershell
$env:PYTHONPATH = "$env:TEMP\opencode\piper_new"
"¡Goooool de Río Plate! Se viene abajo el estadio, dos a uno." |
  python -m piper -m "$env:TEMP\opencode\voces_alt\es_MX-ald-medium.onnx" -f gol.wav
```

Descargas de los modelos (Hugging Face, `rhasspy/piper-voices`):

- `es/es_MX/claude/high/es_MX-claude-high.onnx` (+ `.onnx.json`)
- `es/es_MX/ald/medium/es_MX-ald-medium.onnx` (+ `.onnx.json`)
- `es/es_ES/davefx/medium/es_ES-davefx-medium.onnx` (+ `.onnx.json`)

## 2. Variantes de tono y entrega con la misma voz

Sin descargar modelos se puede cambiar la entrega con las opciones de Piper:
`--length_scale` (velocidad), `--noise_scale` y `--noise_w` (prosodia). No
cambian la identidad de la voz.

También se probó bajar el tono de `daniela` sintetizando más rápido y
reescribiendo el WAV por interpolación (baja tono y formantes, alarga la
duración):

| Muestra | Semitonos | Duración | F0 aprox. |
|---|---:|---:|---:|
| `daniela` original (`gol_local.wav`) | 0 | 3,41 s | 187 Hz |
| `daniela_grave3_gol.wav` | −3 | 3,76 s | 158 Hz |
| `daniela_grave5_gol.wav` | −5 | 4,07 s | 140 Hz |

Sirve para crear un “segundo relator” o un tono más grave de forma barata,
pero el audio suena algo más lento/artificial que una voz entrenada; no
reemplaza una voz nativa para producción.

## 3. Conseguir una identidad nueva (por ejemplo, relator argentino masculino)

Piper no tiene voz `es_AR` masculina en el catálogo. Caminos posibles:

1. **Entrenar/fine-tunear un modelo Piper** con el subconjunto masculino de
   OpenSLR 61 (español argentino, CC BY-SA 4.0; el dataset tiene ~1,2 GB por
   género). Es el camino más fiel al estilo del juego, pero exige pipeline de
   entrenamiento y GPU; el modelo resultante se guarda como asset offline.
2. **Clonación de voz offline** con Chatterbox Multilingual V3 (MIT, español
   latinoamericano, CPU) u otras herramientas tipo F5-TTS/XTTS. Requiere
   runtime pesado (Python/PyTorch/ONNX) y revisar la licencia de la voz de
   referencia; no encaja como dependencia del runtime Rust, aunque podría usarse
   solo para pre-generar assets.
3. **Voces del sistema (SAPI):** ya existe como fallback en `voice.rs`; los
   timbres dependen de los idiomas instalados en Windows y la calidad es inferior
   a Piper.

## Resumen de compatibilidad y licencias

- Las muestras `es_MX-claude-high_*.wav` las generó el `piper.exe` actual.
- Las muestras `es_MX-ald-medium_*.wav` y `es_ES-davefx-medium_*.wav` las
  generó `piper-tts 1.9.2`.
- Los modelos descargados quedaron en `%TEMP%\opencode\voces_alt`, no en el
  repo (igual que `tools/tts/models`, los `.onnx` no se versionan).
- Licencias de cada voz: ver la tabla; atribuir dataset/autores si se elige una
  voz CC BY / BY-SA.
