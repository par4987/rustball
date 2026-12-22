# Rustball para jugar en Windows y Linux

Esta carpeta tiene todo lo necesario para empaquetar el juego y compartirlo
con quien no sabe compilar ni abrir una terminal.

## Windows: doble clic en el instalador

Si te pasaron **`Rustball-<versión>-Setup.exe`**:

1. Doble clic.
2. Listo: se instala en tu usuario (no pide contraseña de administrador),
   deja un acceso directo en el escritorio y en el menú de inicio, y abre
   el juego.

Si te pasaron el **ZIP portable** (`Rustball-<versión>-portable-win64.zip`):

1. Clic derecho → "Extraer todo".
2. Entrá a la carpeta y hacé doble clic en `rustball.exe`.

No hace falta instalar nada más. Windows puede mostrar un aviso azul de
"Windows protegió tu PC": es porque el juego no está firmado digitalmente.
Elegí **"Más información" → "Ejecutar de todas formas"**.

### ¿Dónde quedan las partidas?

En la carpeta `saves` que está junto al juego:

- Instalador: `%LOCALAPPDATA%\Rustball\saves`
- Portable: `saves` al lado de `rustball.exe`

Si movés el juego de lugar, llevá la carpeta completa para no perder nada.

### Para desinstalar (Windows)

Borrá esta carpeta y los accesos directos:

- `%LOCALAPPDATA%\Rustball`
- `Rustball.lnk` del escritorio y del menú de inicio

## Linux

**Importante:** el ejecutable de Linux se compila en una máquina Linux
(o WSL), no en Windows. Un binario de Linux no se puede compilar en Windows
con las herramientas de este proyecto, y por eso en esta máquina Windows no
se puede verificar ni probar el paquete Linux: queda preparado para correrlo
allá.

En la máquina Linux, desde la raíz del repositorio:

```bash
./packaging/linux/build.sh
```

Eso deja en `packaging/dist/linux/`:

- Un `.tar.gz` con `play.sh` (siempre).
- Un `.AppImage` si encuentra o puede descargar `appimagetool` (doble clic,
  no requiere instalar nada).

Para el `.tar.gz`: descomprimí y hacé doble clic en `play.sh` (o
`./play.sh` en una terminal). El script avisa si falta alguna biblioteca
del sistema. Las partidas quedan en `~/.local/share/Rustball/saves/`.

## Para quien empaqueta (desarrollo)

Requisitos: Rust + cargo, PowerShell (Windows) / bash (Linux). Los scripts
compilan con `--offline` (`packaging\windows\build.ps1:67` y
`packaging\linux\build.sh:50`) apoyándose en un vendor **local que no está en el
repo**: `.cargo/config.toml` reemplaza crates.io por `directory = "vendor_v2"`, y
`.gitignore:4-7` excluye `/vendor_v2/` y `/.cargo/`. En un clon nuevo sin ese
vendor hay que generarlo o compilar con acceso a crates.io (quitando
`--offline`). Además, `Cargo.lock` no tiene checksums (`checksum =` no aparece en
ninguno de sus 252 paquetes) porque se generó con `vendor_v2/`; cargo lo
reescribe al resolver contra crates.io (ver `docs/PORT_LINUX.md`, sección
«Pendientes»).

```powershell
# Windows: compila release, arma portable + ZIP + instalador IExpress
powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1

# Reusar el release ya compilado (si otro proceso está editando crates/)
powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1 -SkipBuild

# Regenerar el icono (Pillow)
python packaging\generate_icon.py
```

```bash
# Linux: compila release, arma AppDir + tar.gz (+ AppImage si puede)
./packaging/linux/build.sh
SKIP_BUILD=1 ./packaging/linux/build.sh   # reusar target/release/rustball
```

Salida de Windows en `packaging/dist/windows/`:

| Archivo | Qué es |
| --- | --- |
| `Rustball-portable/` | Carpeta lista para copiar |
| `Rustball-<versión>-portable-win64.zip` | ZIP de esa carpeta |
| `Rustball-<versión>-Setup.exe` | Instalador (IExpress) |
| `Rustball-setup.sed` | Directiva que genera el instalador |

El `.exe` se genera de forma reproducible en el sentido de que siempre sale
del mismo script y la misma `.sed` (no hay pasos manuales en la interfaz de
IExpress); IExpress mete timestamps internos, así que no es idéntico byte a
byte entre corridas.

Tamaños de referencia con la versión 0.1.0 en Windows (pueden variar):
`rustball.exe` 13,6 MB, ZIP portable 5,4 MB, instalador 4,2 MB.

Notas técnicas:

- El juego guarda en `saves/` **relativo al directorio de trabajo**, por eso
  los accesos directos y `play.sh` fijan ese directorio a una carpeta
  escribible.
- `build.ps1` genera la `.sed` y ejecuta
  `iexpress.exe /N /Q Rustball-setup.sed` desde la carpeta de la `.sed`
  (IExpress falla si la ruta tiene espacios y se le pasa entre comillas).
