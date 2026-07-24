param(
    [string]$InstallDir = "$env:LOCALAPPDATA\PuduTranscript",
    [string]$Distro = "Ubuntu"
)

$ErrorActionPreference = "Stop"
$PackageRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$ColabDestination = "/usr/local/lib/pudu-transcript/colab"

if (-not (Get-Command wsl.exe -ErrorAction SilentlyContinue)) {
    throw "WSL no está instalado. Ejecuta 'wsl --install -d Ubuntu', reinicia Windows y vuelve a ejecutar este instalador."
}

$wslDistros = @(wsl.exe --list --quiet 2>$null | ForEach-Object { $_.Trim() } | Where-Object { $_ })
if ($wslDistros -notcontains $Distro) {
    throw "No se encontró la distribución WSL '$Distro'. Ejecuta 'wsl --install -d $Distro', reinicia Windows si se solicita y vuelve a ejecutar este instalador."
}

New-Item -ItemType Directory -Force -Path "$InstallDir\libexec" | Out-Null
Copy-Item "$PackageRoot\pudu-transcript.exe" "$InstallDir\pudu-transcript.exe" -Force
Copy-Item "$PackageRoot\libexec\yt-dlp.exe" "$InstallDir\libexec\yt-dlp.exe" -Force
Copy-Item "$PackageRoot\libexec\deno.exe" "$InstallDir\libexec\deno.exe" -Force
Copy-Item "$PackageRoot\libexec\colab" "$InstallDir\libexec\colab" -Force

$colabWindowsPath = (Resolve-Path "$InstallDir\libexec\colab").Path
$colabWslPath = (wsl.exe --distribution $Distro --exec wslpath -a -u "$colabWindowsPath").Trim()
if ($LASTEXITCODE -ne 0 -or -not $colabWslPath) {
    throw "No se pudo convertir la ruta del sidecar Colab para WSL."
}

wsl.exe --distribution $Distro --user root -- bash -lc "mkdir -p /usr/local/lib/pudu-transcript && cp '$colabWslPath' '$ColabDestination' && chmod 755 '$ColabDestination'"
if ($LASTEXITCODE -ne 0) {
    throw "No se pudo instalar el sidecar Colab dentro de WSL."
}

wsl.exe --distribution $Distro --exec $ColabDestination version | Out-Host
if ($LASTEXITCODE -ne 0) {
    throw "El sidecar Colab no pudo ejecutarse dentro de WSL."
}

Write-Host "Pudu Transcript instalado en $InstallDir"
Write-Host "Ejecuta: $InstallDir\pudu-transcript.exe"
Write-Host "Si usas otra distribución, configura PUDU_TRANSCRIPT_WSL_DISTRO=$Distro antes de iniciar la aplicación."
