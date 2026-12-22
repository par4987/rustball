#!/usr/bin/env bash
# Compila Rustball en Linux y arma un paquete para compartir.
#
#   ./packaging/linux/build.sh
#
# Genera en packaging/dist/linux/:
#   - Rustball-<version>-x86_64.AppImage   (si hay appimagetool)
#   - Rustball-<version>-linux-x86_64.tar.gz (siempre, como alternativa)
#
# IMPORTANTE: el binario de Linux hay que compilarlo en Linux (o WSL). Desde
# Windows no se puede generar: este script se niega a correr fuera de Linux.
#
# Variables opcionales:
#   SKIP_BUILD=1     usa target/release/rustball ya compilado
#   ALLOW_DOWNLOAD=0 no intenta descargar appimagetool
#   APPIMAGETOOL=ruta/a/appimagetool
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
DIST="$ROOT/packaging/dist/linux"
ICON="$HERE/rustball.png"
EXE="$ROOT/target/release/rustball"

if [ "$(uname -s)" != "Linux" ]; then
    echo "ERROR: este script debe correrse en Linux (o WSL)." >&2
    echo "En Windows usá packaging/windows/build.ps1." >&2
    exit 1
fi

if [ ! -f "$ICON" ]; then
    echo "ERROR: falta el icono $ICON" >&2
    echo "Generalo en Windows con: python packaging/generate_icon.py" >&2
    exit 1
fi

VERSION="$(sed -n '/^\[workspace\.package\]/,/^\[/p' "$ROOT/Cargo.toml" \
    | sed -n 's/^version *= *"\([^"]*\)".*/\1/p' | head -n1)"
VERSION="${VERSION:-0.0.0}"
ARCH="$(uname -m)"
case "$ARCH" in
    x86_64|aarch64|armv7l) ;;
    *) ARCH="x86_64" ;;
esac

echo "==> Rustball $VERSION - empaquetado Linux ($ARCH)"

if [ "${SKIP_BUILD:-0}" != "1" ]; then
    echo "==> Compilando release de rb-app (offline)"
    ( cd "$ROOT" && cargo build --release -p rb-app --offline )
fi

if [ ! -x "$EXE" ]; then
    echo "ERROR: no existe $EXE. Compilá con: cargo build --release -p rb-app --offline" >&2
    exit 1
fi

rm -rf "$DIST"
mkdir -p "$DIST"
APPDIR="$DIST/Rustball.AppDir"
mkdir -p "$APPDIR/usr/bin" \
         "$APPDIR/usr/share/applications" \
         "$APPDIR/usr/share/icons/hicolor/256x256/apps"

install -m755 "$EXE" "$APPDIR/usr/bin/rustball"
install -m644 "$HERE/rustball.desktop" "$APPDIR/usr/share/applications/rustball.desktop"
install -m644 "$ICON" "$APPDIR/usr/share/icons/hicolor/256x256/apps/rustball.png"
cp "$APPDIR/usr/share/applications/rustball.desktop" "$APPDIR/rustball.desktop"
cp "$ICON" "$APPDIR/rustball.png"

# AppRun: el juego guarda saves/ relativo al directorio de trabajo, así que
# nos movemos a una carpeta escribible del usuario antes de ejecutarlo.
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}/Rustball"
mkdir -p "$DATA/saves"
cd "$DATA" || exit 1
exec "$HERE/usr/bin/rustball" "$@"
EOF
chmod 755 "$APPDIR/AppRun"

# ---------------------------------------------------------------- tar.gz
echo "==> Armando tar.gz"
TARNAME="Rustball-$VERSION-linux-$ARCH"
TARDIR="$DIST/$TARNAME"
mkdir -p "$TARDIR"
install -m755 "$EXE" "$TARDIR/rustball"
install -m644 "$ICON" "$TARDIR/rustball.png"
install -m644 "$HERE/rustball.desktop" "$TARDIR/rustball.desktop"
install -m644 "$ROOT/LICENSE-MIT" "$TARDIR/LICENSE-MIT"
install -m644 "$ROOT/LICENSE-APACHE" "$TARDIR/LICENSE-APACHE"

cat > "$TARDIR/play.sh" <<'EOF'
#!/bin/sh
# Abre Rustball. Doble clic o: ./play.sh
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
BIN="$HERE/rustball"

if [ ! -x "$BIN" ]; then
    echo "No se encontró el ejecutable $BIN" >&2
    exit 1
fi

# Dependencias mínimas: bibliotecas del sistema que falten.
if command -v ldd >/dev/null 2>&1; then
    MISSING="$(ldd "$BIN" 2>/dev/null | grep 'not found' || true)"
    if [ -n "$MISSING" ]; then
        echo "Faltan bibliotecas del sistema:" >&2
        echo "$MISSING" >&2
        echo "" >&2
        echo "En Debian/Ubuntu: sudo apt install libx11-6 libxkbcommon0 libwayland-client0" >&2
        echo "En Fedora:        sudo dnf install libX11 libxkbcommon wayland-libs-client" >&2
        exit 1
    fi
fi

if [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ]; then
    echo "Aviso: no parece haber entorno gráfico (DISPLAY/WAYLAND_DISPLAY vacíos)." >&2
fi

# El juego guarda saves/ relativo al directorio de trabajo: usamos una
# carpeta escribible del usuario.
DATA="${XDG_DATA_HOME:-$HOME/.local/share}/Rustball"
mkdir -p "$DATA/saves"
cd "$DATA"
exec "$BIN" "$@"
EOF
chmod 755 "$TARDIR/play.sh"

cat > "$TARDIR/README.txt" <<EOF
Rustball $VERSION - Linux (64 bits)

1. Descomprimí el tar.gz.
2. Doble clic en play.sh (o abrí una terminal en la carpeta y ejecutá ./play.sh).

Si no abre:
  - Asegurate de tener entorno gráfico (X11 o Wayland).
  - Si falta alguna biblioteca, el script te dice cuál instalar.
  - Podés ejecutarlo desde una terminal para ver el error completo.

Las partidas y ajustes se guardan en:
  ~/.local/share/Rustball/saves/

Licencia: MIT OR Apache-2.0. Ver LICENSE.txt.
EOF

cat > "$TARDIR/LICENSE.txt" <<EOF
Rustball se distribuye bajo licencia doble MIT OR Apache-2.0.
El texto completo está en LICENSE-MIT y LICENSE-APACHE.
EOF

( cd "$DIST" && tar -czf "$TARNAME.tar.gz" "$TARNAME" )
rm -rf "$TARDIR"

# --------------------------------------------------------------- AppImage
APPIMAGETOOL="${APPIMAGETOOL:-}"
if [ -z "$APPIMAGETOOL" ] && command -v appimagetool >/dev/null 2>&1; then
    APPIMAGETOOL="$(command -v appimagetool)"
fi
if [ -z "$APPIMAGETOOL" ] && [ "${ALLOW_DOWNLOAD:-1}" = "1" ] && command -v curl >/dev/null 2>&1; then
    TOOLS="$ROOT/packaging/dist/tools"
    mkdir -p "$TOOLS"
    for URL in \
        "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage" \
        "https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-x86_64.AppImage"
    do
        echo "==> Descargando appimagetool desde $URL"
        if curl -fL --retry 2 -o "$TOOLS/appimagetool" "$URL"; then
            chmod +x "$TOOLS/appimagetool"
            APPIMAGETOOL="$TOOLS/appimagetool"
            break
        fi
    done
fi

if [ -n "$APPIMAGETOOL" ] && [ -x "$APPIMAGETOOL" ]; then
    echo "==> Generando AppImage con $APPIMAGETOOL"
    ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 \
        "$APPIMAGETOOL" "$APPDIR" "$DIST/Rustball-$VERSION-$ARCH.AppImage"
else
    echo "==> appimagetool no disponible: se deja solo el tar.gz."
    echo "    Para AppImage: bajá appimagetool y volvé a correr con APPIMAGETOOL=ruta."
fi

echo ""
echo "==> Artefactos en $DIST"
ls -lh "$DIST" | sed 's/^/    /'
