#!/usr/bin/env python3
"""Descarga el binario de Piper y la voz es_AR-daniela-high para Windows.

Reproduce la instalación local de `tools/tts/`:

    python tools/tts/download_tts.py

- Binario: rhasspy/piper release 2023.11.14-2 (piper_windows_amd64.zip) -> tools/tts/piper/
- Voz:     rhasspy/piper-voices es_AR-daniela-high (high, 22 kHz) -> tools/tts/models/

Verifica tamaños y hashes conocidos; si un archivo ya existe y coincide, no lo
vuelve a bajar. Usa sólo la librería estándar (urllib, zipfile, hashlib).
"""

import hashlib
import os
import sys
import urllib.request
import zipfile

PIPER_VERSION = "2023.11.14-2"
PIPER_ZIP_URL = (
    "https://github.com/rhasspy/piper/releases/download/"
    f"{PIPER_VERSION}/piper_windows_amd64.zip"
)
PIPER_ZIP_SHA256 = "f3c58906402b24f3a96d92145f58acba6d86c9b5db896d207f78dc80811efcea"

VOICE_KEY = "es_AR-daniela-high"
HF_BASE = "https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_AR/daniela/high/"
VOICE_FILES = {
    # nombre local: (url, tamaño esperado, md5 esperado)
    "es_AR-daniela-high.onnx": (
        HF_BASE + "es_AR-daniela-high.onnx",
        114199011,
        "e373fb657c93877dbc438badeadff4cb",
    ),
    "es_AR-daniela-high.onnx.json": (
        HF_BASE + "es_AR-daniela-high.onnx.json",
        7248,
        "b68d699a1779d98ee94c0cd9a08ba95b",
    ),
    "es_AR-daniela-high.MODEL_CARD": (
        HF_BASE + "MODEL_CARD",
        353,
        "1e357c5feb1d21ab92edad22503244ac",
    ),
}

HERE = os.path.dirname(os.path.abspath(__file__))
PIPER_DIR = os.path.join(HERE, "piper")
MODELS_DIR = os.path.join(HERE, "models")
USER_AGENT = "rustball-tts-setup/1.0"


def _digest(path, algorithm):
    h = hashlib.new(algorithm)
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def _matches(path, size, algorithm, expected):
    if not os.path.isfile(path) or os.path.getsize(path) != size:
        return False
    return _digest(path, algorithm) == expected


def download(url, dest, size, algorithm, expected):
    """Baja `url` a `dest` si no está ya con el tamaño/hash esperados."""
    if _matches(dest, size, algorithm, expected):
        print(f"  ya está: {os.path.relpath(dest, HERE)} ({size:,} bytes)")
        return
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    partial = dest + ".part"
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    print(f"  bajando: {url}")
    with urllib.request.urlopen(req, timeout=600) as response, open(partial, "wb") as out:
        total = int(response.headers.get("Content-Length") or 0)
        written = 0
        while True:
            chunk = response.read(1 << 20)
            if not chunk:
                break
            out.write(chunk)
            written += len(chunk)
            if total:
                pct = 100.0 * written / total
                sys.stdout.write(f"\r    {written / 1e6:8.2f} / {total / 1e6:.2f} MB ({pct:5.1f}%)")
                sys.stdout.flush()
    sys.stdout.write("\n")
    if not _matches(partial, size, algorithm, expected):
        got_size = os.path.getsize(partial)
        got_hash = _digest(partial, algorithm)
        os.replace(partial, dest + ".corrupto")
        raise SystemExit(
            f"ERROR: {dest} no coincide (tamaño {got_size:,} vs {size:,}; "
            f"{algorithm} {got_hash} vs {expected})"
        )
    os.replace(partial, dest)
    print(f"  listo:   {os.path.relpath(dest, HERE)} ({size:,} bytes, {algorithm} OK)")


def install_piper():
    print(f"Piper {PIPER_VERSION} (Windows amd64)")
    if os.path.isfile(os.path.join(PIPER_DIR, "piper.exe")):
        print("  ya está: piper/piper.exe")
        return
    tmp_zip = os.path.join(HERE, "piper_windows_amd64.zip")
    download(PIPER_ZIP_URL, tmp_zip, 22477236, "sha256", PIPER_ZIP_SHA256)
    with zipfile.ZipFile(tmp_zip) as archive:
        for info in archive.infolist():
            parts = info.filename.split("/", 1)
            if len(parts) != 2 or parts[0] != "piper" or not parts[1]:
                continue  # descarta el directorio raíz "piper/"
            target = os.path.join(PIPER_DIR, parts[1])
            if info.is_dir():
                os.makedirs(target, exist_ok=True)
                continue
            os.makedirs(os.path.dirname(target), exist_ok=True)
            with archive.open(info) as src, open(target, "wb") as dst:
                while True:
                    chunk = src.read(1 << 20)
                    if not chunk:
                        break
                    dst.write(chunk)
    os.remove(tmp_zip)
    print(f"  extraído en: {os.path.relpath(PIPER_DIR, HERE)}")


def install_voice():
    print(f"Voz {VOICE_KEY} (rhasspy/piper-voices)")
    for name, (url, size, md5) in VOICE_FILES.items():
        download(url, os.path.join(MODELS_DIR, name), size, "md5", md5)


def main():
    install_piper()
    install_voice()
    print()
    print("Variables de entorno para usar la voz:")
    print(f'  $env:RUSTBALL_PIPER_BIN   = "{os.path.join(PIPER_DIR, "piper.exe")}"')
    print(f'  $env:RUSTBALL_PIPER_MODEL = "{os.path.join(MODELS_DIR, "es_AR-daniela-high.onnx")}"')


if __name__ == "__main__":
    main()
