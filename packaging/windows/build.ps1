<#
.SYNOPSIS
    Compila Rustball para Windows y genera los artefactos para compartir:
    carpeta portable, ZIP portable e instalador EXE (IExpress).

.DESCRIPTION
    Requiere Windows, Rust (cargo) y PowerShell 5.1 o superior.
    Los artefactos se dejan en packaging\dist\windows\.

    El instalador copia el juego a %LOCALAPPDATA%\Rustball, crea accesos
    directos en el escritorio y en el menú de inicio (con el directorio de
    trabajo correcto, para que la carpeta saves\ se cree ahí) y abre el juego.

.PARAMETER SkipBuild
    No compila; usa target\release\rustball.exe ya existente.

.PARAMETER SkipInstaller
    No genera el instalador EXE con IExpress.

.PARAMETER SkipZip
    No genera el ZIP portable.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1 -SkipBuild
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$SkipInstaller,
    [switch]$SkipZip
)

$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$Packaging = (Resolve-Path (Join-Path $ScriptDir '..')).Path
$RepoRoot = (Resolve-Path (Join-Path $Packaging '..')).Path
$WinDist = Join-Path $Packaging 'dist\windows'
$Exe = Join-Path $RepoRoot 'target\release\rustball.exe'
$Icon = Join-Path $Packaging 'icon.ico'

function Write-Step([string]$Message) {
    Write-Host ''
    Write-Host "==> $Message" -ForegroundColor Cyan
}

function Get-RustballVersion {
    $toml = Get-Content (Join-Path $RepoRoot 'Cargo.toml') -Raw
    if ($toml -match '(?ms)^\[workspace\.package\].*?^\s*version\s*=\s*"([^"]+)"') {
        return $Matches[1]
    }
    return '0.0.0'
}

$Version = Get-RustballVersion
Write-Step "Rustball $Version - empaquetado Windows"
Write-Host "    Repositorio: $RepoRoot"

# ---------------------------------------------------------------- compilación
if (-not $SkipBuild) {
    Write-Step 'Compilando release de rb-app (offline)'
    Push-Location $RepoRoot
    try {
        & cargo build --release -p rb-app --offline
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build falló con código $LASTEXITCODE. Si otro agente está editando crates/, reintentá más tarde."
        }
    }
    finally {
        Pop-Location
    }
}

if (-not (Test-Path $Exe)) {
    throw "No existe $Exe. Compilá rb-app con: cargo build --release -p rb-app --offline"
}

# ------------------------------------------------------------------- limpieza
# Solo se borra lo que se va a regenerar, así -SkipZip / -SkipInstaller no
# pisan artefactos de una corrida anterior.
New-Item -ItemType Directory -Path $WinDist -Force | Out-Null
$Portable = Join-Path $WinDist 'Rustball-portable'
if (Test-Path $Portable) {
    Remove-Item -Path $Portable -Recurse -Force
}
Get-ChildItem -Path $WinDist -Filter 'Rustball-*-portable-win64.zip' -File -ErrorAction SilentlyContinue |
    Remove-Item -Force
if (-not $SkipInstaller) {
    $Stage = Join-Path $WinDist 'installer-stage'
    if (Test-Path $Stage) {
        Remove-Item -Path $Stage -Recurse -Force
    }
    Get-ChildItem -Path $WinDist -Filter 'Rustball-*-Setup.exe' -File -ErrorAction SilentlyContinue |
        Remove-Item -Force
    $SedPath = Join-Path $WinDist 'Rustball-setup.sed'
    if (Test-Path $SedPath) {
        Remove-Item -Path $SedPath -Force
    }
}

# ----------------------------------------------------------- carpeta portable
Write-Step 'Armando carpeta portable'
New-Item -ItemType Directory -Path $Portable -Force | Out-Null
Copy-Item $Exe (Join-Path $Portable 'rustball.exe')

$ReadmeTxt = @"
Rustball $Version - Juego de fútbol offline

Doble clic en rustball.exe para jugar. No hace falta instalar nada.

- Las partidas y los ajustes se guardan en la carpeta "saves" que se crea
  al lado de rustball.exe. Si movés el juego a otro lugar, llevá la carpeta
  completa para no perder tus partidas.
- Requisitos: Windows 10 u 11, 64 bits.
- Si Windows muestra el aviso "Windows protegió tu PC" / "aplicación no
  reconocida", elegí "Más información" y después "Ejecutar de todas formas".
  El juego no está firmado digitalmente.
- Si aparece un error de "VCRUNTIME140.dll", instalá el Microsoft Visual C++
  Redistributable 2015-2022 (x64) desde el sitio de Microsoft.
- Para desinstalar: borrá la carpeta donde lo descomprimiste.

Licencia: MIT OR Apache-2.0. Ver LICENSE.txt.
"@
Set-Content -Path (Join-Path $Portable 'README.txt') -Value $ReadmeTxt -Encoding UTF8

$LicenseLines = @(
    "Rustball se distribuye bajo licencia doble MIT OR Apache-2.0.",
    "El texto completo de cada licencia está a continuación.",
    "",
    "================ MIT ================",
    (Get-Content (Join-Path $RepoRoot 'LICENSE-MIT') -Raw),
    "============ Apache-2.0 ============",
    (Get-Content (Join-Path $RepoRoot 'LICENSE-APACHE') -Raw)
)
Set-Content -Path (Join-Path $Portable 'LICENSE.txt') -Value $LicenseLines -Encoding UTF8

if (-not $SkipZip) {
    Write-Step 'Generando ZIP portable'
    $Zip = Join-Path $WinDist "Rustball-$Version-portable-win64.zip"
    Compress-Archive -Path $Portable -DestinationPath $Zip -Force
    Write-Host "    $Zip"
}

# ------------------------------------------------------------------ instalador
if (-not $SkipInstaller) {
    Write-Step 'Armando instalador con IExpress'

    $IExpress = Join-Path $env:WINDIR 'System32\iexpress.exe'
    if (-not (Test-Path $IExpress)) {
        throw "No se encontró IExpress en $IExpress"
    }
    if (-not (Test-Path $Icon)) {
        throw "Falta el icono $Icon. Generálo con: python packaging\generate_icon.py"
    }

    New-Item -ItemType Directory -Path $Stage -Force | Out-Null
    Copy-Item $Exe (Join-Path $Stage 'rustball.exe')
    Copy-Item $Icon (Join-Path $Stage 'icon.ico')
    Copy-Item (Join-Path $ScriptDir 'install.ps1') (Join-Path $Stage 'install.ps1')

    $InstallCmd = @"
@echo off
title Instalador de Rustball
echo.
echo  Instalando Rustball...
echo.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
"@
    Set-Content -Path (Join-Path $Stage 'install.cmd') -Value $InstallCmd -Encoding ASCII

    $SetupExe = Join-Path $WinDist "Rustball-$Version-Setup.exe"

    # El SED se genera siempre igual a partir de las rutas del repo: el
    # proceso es reproducible (mismo script -> mismo paquete), aunque el EXE
    # resultante no sea idéntico byte a byte por los timestamps internos.
    $SourceDir = $Stage.TrimEnd('\') + '\'
    $SedLines = @(
        '[Version]',
        'Class=IEXPRESS',
        'SEDVersion=3',
        '[Options]',
        'PackagePurpose=InstallApp',
        'ShowInstallProgramWindow=1',
        'HideExtractAnimation=1',
        'UseLongFileName=1',
        'InsideCompressed=0',
        'CAB_FixedSize=0',
        'CAB_ResvCodeSigning=0',
        'RebootMode=N',
        'InstallPrompt=%InstallPrompt%',
        'DisplayLicense=%DisplayLicense%',
        'FinishMessage=%FinishMessage%',
        'TargetName=%TargetName%',
        'FriendlyName=%FriendlyName%',
        'AppLaunched=%AppLaunched%',
        'PostInstallCmd=%PostInstallCmd%',
        'AdminQuietInstCmd=%AdminQuietInstCmd%',
        'UserQuietInstCmd=%UserQuietInstCmd%',
        'SourceFiles=SourceFiles',
        '[Strings]',
        'InstallPrompt=',
        'DisplayLicense=',
        'FinishMessage=',
        "TargetName=$SetupExe",
        'FriendlyName=Rustball',
        'AppLaunched=install.cmd',
        'PostInstallCmd=<None>',
        'AdminQuietInstCmd=',
        'UserQuietInstCmd=',
        'FILE0="rustball.exe"',
        'FILE1="install.ps1"',
        'FILE2="install.cmd"',
        'FILE3="icon.ico"',
        '[SourceFiles]',
        "SourceFiles0=$SourceDir",
        '[SourceFiles0]',
        '%FILE0%=',
        '%FILE1%=',
        '%FILE2%=',
        '%FILE3%='
    )
    Set-Content -Path $SedPath -Value ($SedLines -join "`r`n") -Encoding ASCII -NoNewline

    # IExpress tiene un bug al resolver rutas con espacios: hay que ejecutarlo
    # parado en la carpeta del SED y pasarle solo el nombre del archivo.
    $Process = Start-Process -FilePath $IExpress `
        -ArgumentList '/N', '/Q', 'Rustball-setup.sed' `
        -WorkingDirectory $WinDist -Wait -PassThru
    if ($Process.ExitCode -ne 0) {
        throw "IExpress falló con código $($Process.ExitCode). Revisá $SedPath"
    }
    if (-not (Test-Path $SetupExe)) {
        throw "IExpress terminó pero no generó $SetupExe"
    }
    Write-Host "    $SetupExe"
}

# --------------------------------------------------------------------- resumen
Write-Step 'Artefactos generados'
Get-ChildItem $WinDist -File | ForEach-Object {
    Write-Host ("    {0,-42} {1,10:N0} bytes" -f $_.Name, $_.Length)
}
