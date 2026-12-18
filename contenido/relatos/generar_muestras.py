#!/usr/bin/env python3
"""Genera las muestras de voz del paquete de relatos con Piper (offline).

Usa el Piper y la voz es_AR-daniela-high ya instalados en tools/tts. No toca
el juego: solo escribe WAV en contenido/relatos/muestras/.

    python contenido/relatos/generar_muestras.py
"""

from __future__ import annotations

import os
import subprocess
import sys
import wave
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
PIPER = REPO / "tools" / "tts" / "piper" / "piper.exe"
MODEL = REPO / "tools" / "tts" / "models" / "es_AR-daniela-high.onnx"
OUT_DIR = HERE / "muestras"

SAMPLES = {
    "gol_local": "¡Goooool de Río Plate! Se viene abajo el estadio, dos a uno.",
    "atajada": "¡Atajada increíble! El arquero se quedó con el grito.",
    "penal": "¡Penal! Silencio y a respirar hondo.",
    "contexto_momentum": (
        "¡Cambia la inercia! Río Plate se hace de la pelota "
        "con sesenta y dos por ciento de posesión."
    ),
    "final": "¡Final del partido! Dos a uno.",
    "cierre_local": "¡Se terminó! Río Plate se queda con el triunfo por dos a uno.",
}


def main() -> int:
    for required in (PIPER, MODEL):
        if not required.is_file():
            print(f"falta {required}; ver tools/tts/README.md", file=sys.stderr)
            return 1

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    for name, text in SAMPLES.items():
        out = OUT_DIR / f"{name}.wav"
        result = subprocess.run(
            [str(PIPER), "--model", str(MODEL), "--output_file", str(out)],
            input=text.encode("utf-8"),
            cwd=str(PIPER.parent),
            capture_output=True,
            timeout=300,
        )
        if result.returncode != 0:
            sys.stderr.write(result.stderr.decode("utf-8", "replace"))
            print(f"{name}: piper fallo con codigo {result.returncode}", file=sys.stderr)
            return 1
        with wave.open(str(out)) as wav:
            seconds = wav.getnframes() / wav.getframerate()
            print(
                f"{out.relative_to(REPO)}: {seconds:.2f} s, "
                f"{wav.getframerate()} Hz, {out.stat().st_size} bytes"
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
