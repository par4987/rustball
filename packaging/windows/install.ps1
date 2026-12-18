<#
.SYNOPSIS
    Instala Rustball para el usuario actual (lo usa Rustball-Setup.exe).

.DESCRIPTION
    - Copia el juego a %LOCALAPPDATA%\Rustball
    - Crea accesos directos en el escritorio y en el menú de inicio
    - Abre el juego

    Los accesos directos apuntan al ejecutable con WorkingDirectory en la
    carpeta de instalación: el juego guarda sus partidas en saves\ relativo
    al directorio de trabajo, así que esa carpeta debe quedar ahí.

    No requiere permisos de administrador.
#>
$ErrorActionPreference = 'Stop'

$InstallDir = Join-Path $env:LOCALAPPDATA 'Rustball'
$Exe = Join-Path $InstallDir 'rustball.exe'
$Icon = Join-Path $InstallDir 'icon.ico'
$Saves = Join-Path $InstallDir 'saves'
# Modo de prueba (lo usa la verificación del empaquetado): copia los archivos
# pero no crea accesos directos ni abre el juego.
$InstallOnly = $env:RUSTBALL_INSTALL_ONLY -eq '1'

function Show-Error([string]$Message) {
    try {
        $shell = New-Object -ComObject WScript.Shell
        $null = $shell.Popup($Message, 0, 'Rustball', 16)
    }
    catch {
        Write-Host $Message
        Read-Host 'Presioná Enter para cerrar'
    }
}

try {
    Write-Host "Instalando Rustball en: $InstallDir"
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    New-Item -ItemType Directory -Path $Saves -Force | Out-Null

    Copy-Item (Join-Path $PSScriptRoot 'rustball.exe') $Exe -Force
    if (Test-Path (Join-Path $PSScriptRoot 'icon.ico')) {
        Copy-Item (Join-Path $PSScriptRoot 'icon.ico') $Icon -Force
    }

    # El ejecutable usa la biblioteca de Visual C++ (VCRUNTIME140.dll). Casi
    # siempre está en Windows, pero si falta el juego no puede abrir.
    $VcRuntime = Join-Path $env:WINDIR 'System32\vcruntime140.dll'
    if (-not (Test-Path $VcRuntime)) {
        Write-Host 'Aviso: falta VCRUNTIME140.dll (Microsoft Visual C++ Redistributable).'
        $Wsh = New-Object -ComObject WScript.Shell
        $null = $Wsh.Popup(
            "Rustball necesita Microsoft Visual C++ 2015-2022 (x64).`n`n" +
            "Se instala con 'vc_redist.x64.exe' desde el sitio oficial de Microsoft.`n`n" +
            "El juego se instaló igual, pero puede no abrir hasta instalar eso.",
            0, 'Rustball', 48)
    }

    if (-not $InstallOnly) {
        # Accesos directos: escritorio y menú de inicio.
        $Wsh = New-Object -ComObject WScript.Shell
        $Shortcuts = @()
        $Desktop = [Environment]::GetFolderPath('Desktop')
        if ($Desktop) {
            $Shortcuts += (Join-Path $Desktop 'Rustball.lnk')
        }
        $Programs = [Environment]::GetFolderPath('Programs')
        if ($Programs) {
            $Shortcuts += (Join-Path $Programs 'Rustball.lnk')
        }

        foreach ($LnkPath in $Shortcuts) {
            $Lnk = $Wsh.CreateShortcut($LnkPath)
            $Lnk.TargetPath = $Exe
            $Lnk.WorkingDirectory = $InstallDir
            if (Test-Path $Icon) {
                $Lnk.IconLocation = "$Icon,0"
            }
            else {
                $Lnk.IconLocation = "$Exe,0"
            }
            $Lnk.Description = 'Rustball - juego de fútbol offline'
            $Lnk.Save()
            Write-Host "  acceso directo: $LnkPath"
        }
    }

    if ($InstallOnly) {
        Write-Host 'Modo de prueba: instalación copiada, no se abre el juego.'
        exit 0
    }
    Write-Host 'Listo. Abriendo Rustball...'
    Start-Process -FilePath $Exe -WorkingDirectory $InstallDir
}
catch {
    Show-Error ("No se pudo instalar Rustball.`n`n" + $_.Exception.Message +
        "`n`nPodés probar la versión portable: descomprimí el ZIP y ejecutá rustball.exe")
    exit 1
}
