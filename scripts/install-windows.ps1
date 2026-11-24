param(
    [string]$InstallDir = "$env:LOCALAPPDATA\PuduTranscript",
    [string]$Distro = "Ubuntu",
    [switch]$SetupWsl,
    [switch]$Authenticate
)

$ErrorActionPreference = "Stop"
$PackageRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$ColabDestination = "/usr/local/lib/pudu-transcript/colab"

try {
# WSL installation requires elevation, but copying the app and authenticating
# must stay under the user's own account.
if ($SetupWsl) {
    if ($Distro -notmatch '^[a-zA-Z0-9_.-]+$') { throw "Nombre de distribucion WSL invalido." }
    $distros = @()
    if (Get-Command wsl.exe -ErrorAction SilentlyContinue) {
        $distros = @(wsl.exe --list --quiet 2>$null | ForEach-Object { $_.Replace("`0", "").Trim() })
    }
    if ($distros -notcontains $Distro) {
        Write-Host "Instalando WSL y $Distro. Windows solicitara permiso de administrador."
        $install = Start-Process -FilePath "wsl.exe" -Verb RunAs -ArgumentList @("--install", "--distribution", $Distro, "--no-launch") -Wait -PassThru
        if ($install.ExitCode -eq 3010) {
            throw "Reinicia Windows y vuelve a pulsar Configurar Windows."
        }
        if ($install.ExitCode -ne 0) { throw "No se pudo instalar WSL. Reinicia Windows si se solicito y vuelve a pulsar Configurar Windows." }
        Write-Host "Si Windows solicito reiniciar, reinicia y vuelve a pulsar Configurar Windows."
        Write-Host "Abre Ubuntu desde Inicio y completa la creacion de tu usuario Linux si se solicita."
        Read-Host "Pulsa Enter cuando hayas terminado la configuracion de Ubuntu"
    }
}

if (-not (Get-Command wsl.exe -ErrorAction SilentlyContinue)) {
    throw "WSL no está instalado. Ejecuta 'wsl --install -d Ubuntu', reinicia Windows y vuelve a ejecutar este instalador."
}

$wslDistros = @(wsl.exe --list --quiet 2>$null | ForEach-Object { $_.Replace("`0", "").Trim() } | Where-Object { $_ })
if ($wslDistros -notcontains $Distro) {
    throw "No se encontró la distribución WSL '$Distro'. Ejecuta 'wsl --install -d $Distro', reinicia Windows si se solicita y vuelve a ejecutar este instalador."
}

. (Join-Path $PackageRoot "windows-validation.ps1")
Assert-WindowsPackage -Directory $PackageRoot

New-Item -ItemType Directory -Force -Path "$InstallDir\libexec" | Out-Null
# Allow repair from an already installed application.
if ([IO.Path]::GetFullPath($PackageRoot).TrimEnd('\') -ne [IO.Path]::GetFullPath($InstallDir).TrimEnd('\')) {
    Copy-Item "$PackageRoot\pudu-transcript.exe" "$InstallDir\pudu-transcript.exe" -Force
    Copy-Item "$PackageRoot\libexec\yt-dlp.exe" "$InstallDir\libexec\yt-dlp.exe" -Force
    Copy-Item "$PackageRoot\libexec\deno.exe" "$InstallDir\libexec\deno.exe" -Force
    Copy-Item "$PackageRoot\libexec\colab" "$InstallDir\libexec\colab" -Force
    Copy-Item $MyInvocation.MyCommand.Path "$InstallDir\install-windows.ps1" -Force
    Copy-Item "$PackageRoot\windows-validation.ps1" "$InstallDir\windows-validation.ps1" -Force
    Copy-Item "$PackageRoot\build-info.json" "$InstallDir\build-info.json" -Force
    Copy-Item "$PackageRoot\libexec\colab.build.json" "$InstallDir\libexec\colab.build.json" -Force
}

$colabWindowsPath = (Resolve-Path "$InstallDir\libexec\colab").Path
$colabWslPath = (wsl.exe --distribution $Distro --exec wslpath -a -u "$colabWindowsPath").Trim()
if ($LASTEXITCODE -ne 0 -or -not $colabWslPath) {
    throw "No se pudo convertir la ruta del sidecar Colab para WSL."
}

# Pass the path as an argument, never as shell source. Windows usernames can
# contain spaces and apostrophes.
@'
import os
import shutil
import sys
os.makedirs('/usr/local/lib/pudu-transcript', exist_ok=True)
shutil.copyfile(sys.argv[1], sys.argv[2])
os.chmod(sys.argv[2], 0o755)
'@ | wsl.exe --distribution $Distro --user root --exec python3 - $colabWslPath $ColabDestination
if ($LASTEXITCODE -ne 0) {
    throw "No se pudo instalar el sidecar Colab dentro de WSL."
}

wsl.exe --distribution $Distro --exec $ColabDestination version | Out-Host
if ($LASTEXITCODE -ne 0) {
    throw "El sidecar Colab no pudo ejecutarse dentro de WSL."
}

# Persist the chosen distro for launches outside this PowerShell session.
[Environment]::SetEnvironmentVariable("PUDU_TRANSCRIPT_WSL_DISTRO", $Distro, "User")
$env:PUDU_TRANSCRIPT_WSL_DISTRO = $Distro
$Shell = New-Object -ComObject WScript.Shell
$Shortcut = $Shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Programs")) "Pudu Transcript.lnk"))
$Shortcut.TargetPath = Join-Path $InstallDir "pudu-transcript.exe"
$Shortcut.WorkingDirectory = $InstallDir
$Shortcut.Save()

Write-Host "Autentica Colab antes de transcribir: wsl -d $Distro --exec $ColabDestination whoami"
Write-Host "Pudu Transcript instalado en $InstallDir"
Write-Host "Ejecuta: $InstallDir\pudu-transcript.exe"
if ($Authenticate) {
    Write-Host "Autenticando Colab. Abre el enlace y pega el codigo cuando se solicite."
    wsl.exe --distribution $Distro --exec $ColabDestination whoami
    if ($LASTEXITCODE -ne 0) { throw "No se pudo autenticar Colab. Vuelve a pulsar Configurar Windows." }
    Read-Host "Configuracion terminada. Pulsa Enter para volver a Pudu Transcript"
}
} catch {
    if ($SetupWsl -or $Authenticate) {
        Write-Host $_ -ForegroundColor Red
        Read-Host "Pulsa Enter para volver a Pudu Transcript"
        exit 1
    }
    throw
}
