#!/usr/bin/env python3
"""Regenera `tools/tts/muestra.wav` con la voz local de Piper.

    python tools/tts/synthesize_sample.py

Manda la frase en UTF-8 al stdin de piper.exe (los acentos y signos de
apertura viajan sin depender de la consola) y valida el WAV resultante.
Requiere haber corrido antes `download_tts.py`.
"""

import os
import subprocess
import sys
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
PIPER = os.path.join(HERE, "piper", "piper.exe")
MODEL = os.path.join(HERE, "models", "es_AR-daniela-high.onnx")
OUT = os.path.join(HERE, "muestra.wav")
TEXT = "¡Gol del equipo local en el último minuto!"


def main():
    for path in (PIPER, MODEL):
        if not os.path.isfile(path):
            raise SystemExit(f"falta {path}; corré primero download_tts.py")
    result = subprocess.run(
        [PIPER, "--model", MODEL, "--output_file", OUT],
        input=TEXT.encode("utf-8"),
        cwd=os.path.dirname(PIPER),  # espeak-ng-data vive junto a piper.exe
        capture_output=True,
        timeout=300,
    )
    if result.returncode != 0:
        sys.stderr.write(result.stderr.decode("utf-8", "replace"))
        raise SystemExit(f"piper falló con código {result.returncode}")
    with wave.open(OUT) as wav:
        seconds = wav.getnframes() / wav.getframerate()
        print(
            f"muestra.wav: {wav.getnchannels()} canal, {wav.getsampwidth() * 8} bits, "
            f"{wav.getframerate()} Hz, {wav.getnframes()} frames ({seconds:.3f} s), "
            f"{os.path.getsize(OUT):,} bytes"
        )


if __name__ == "__main__":
    main()
