#!/usr/bin/env python3
"""Descarga el binario de Piper y la voz es_AR-daniela-high.

Reproduce la instalación local de `tools/tts/`:

    python tools/tts/download_tts.py

- Binario: rhasspy/piper release 2023.11.14-2
  (`piper_windows_amd64.zip` en Windows, `piper_linux_x86_64.tar.gz` en Linux)
  -> tools/tts/piper/
- Voz:     rhasspy/piper-voices es_AR-daniela-high (high, 22 kHz) -> tools/tts/models/

Verifica tamaños y hashes conocidos; si un archivo ya existe y coincide, no lo
vuelve a bajar. Usa sólo la librería estándar (urllib, zipfile, tarfile, hashlib).
"""

import hashlib
import os
import sys
import tarfile
import urllib.request
import zipfile

PIPER_VERSION = "2023.11.14-2"
_RELEASE = (
    "https://github.com/rhasspy/piper/releases/download/" f"{PIPER_VERSION}/"
)
PIPER_WINDOWS = {
    "url": _RELEASE + "piper_windows_amd64.zip",
    "archive": "piper_windows_amd64.zip",
    "size": 22477236,
    "sha256": "f3c58906402b24f3a96d92145f58acba6d86c9b5db896d207f78dc80811efcea",
    "binary": "piper.exe",
}
PIPER_LINUX = {
    "url": _RELEASE + "piper_linux_x86_64.tar.gz",
    "archive": "piper_linux_x86_64.tar.gz",
    "size": 26460462,
    "sha256": "a50cb45f355b7af1f6d758c1b360717877ba0a398cc8cbe6d2a7a3a26e225992",
    "binary": "piper",
}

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


def piper_artifact():
    """Artefacto de Piper para la plataforma actual (Windows o Linux)."""
    if sys.platform.startswith("win"):
        return PIPER_WINDOWS
    if sys.platform.startswith("linux"):
        return PIPER_LINUX
    raise SystemExit(
        f"ERROR: plataforma no soportada: {sys.platform} (se soportan Windows y Linux)"
    )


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


def _extract_zip(archive_path):
    with zipfile.ZipFile(archive_path) as archive:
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


def _extract_tar(archive_path):
    with tarfile.open(archive_path) as archive:
        for member in archive.getmembers():
            parts = member.name.split("/", 1)
            if len(parts) != 2 or parts[0] != "piper" or not parts[1]:
                continue  # descarta el directorio raíz "piper/"
            target = os.path.join(PIPER_DIR, parts[1])
            if member.isdir():
                os.makedirs(target, exist_ok=True)
                continue
            if member.issym():
                # Las .so del paquete son symlinks (libX.so -> libX.so.1 -> libX.so.1.x).
                os.makedirs(os.path.dirname(target), exist_ok=True)
                if os.path.lexists(target):
                    os.remove(target)
                os.symlink(member.linkname, target)
                continue
            if not member.isfile():
                continue
            os.makedirs(os.path.dirname(target), exist_ok=True)
            source = archive.extractfile(member)
            with source, open(target, "wb") as dst:
                while True:
                    chunk = source.read(1 << 20)
                    if not chunk:
                        break
                    dst.write(chunk)
            # Conserva el bit de ejecución del binario y las .so.
            os.chmod(target, member.mode & 0o777)


def install_piper():
    artifact = piper_artifact()
    binary = os.path.join(PIPER_DIR, artifact["binary"])
    print(f"Piper {PIPER_VERSION} ({sys.platform})")
    if os.path.isfile(binary):
        print(f"  ya está: piper/{artifact['binary']}")
        return
    archive_path = os.path.join(HERE, artifact["archive"])
    download(
        artifact["url"], archive_path, artifact["size"], "sha256", artifact["sha256"]
    )
    if artifact["archive"].endswith(".zip"):
        _extract_zip(archive_path)
    else:
        _extract_tar(archive_path)
    os.remove(archive_path)
    if os.path.isfile(binary):
        os.chmod(binary, 0o755)
    print(f"  extraído en: {os.path.relpath(PIPER_DIR, HERE)}")


def install_voice():
    print(f"Voz {VOICE_KEY} (rhasspy/piper-voices)")
    for name, (url, size, md5) in VOICE_FILES.items():
        download(url, os.path.join(MODELS_DIR, name), size, "md5", md5)


def main():
    install_piper()
    install_voice()
    binary = os.path.join(PIPER_DIR, piper_artifact()["binary"])
    model = os.path.join(MODELS_DIR, f"{VOICE_KEY}.onnx")
    print()
    print("Variables de entorno para usar la voz:")
    if sys.platform.startswith("win"):
        print(f'  $env:RUSTBALL_PIPER_BIN   = "{binary}"')
        print(f'  $env:RUSTBALL_PIPER_MODEL = "{model}"')
    else:
        print(f'  export RUSTBALL_PIPER_BIN="{binary}"')
        print(f'  export RUSTBALL_PIPER_MODEL="{model}"')


if __name__ == "__main__":
    main()
