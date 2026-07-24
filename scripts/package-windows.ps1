param(
    [string]$ColabSidecarPath = "$PSScriptRoot\..\sidecars\x86_64-linux\colab"
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path "$PSScriptRoot\..").Path
$SourceRoot = Join-Path $Root ".sidecar-src"
$BuildRoot = Join-Path $Root ".sidecar-build"
$DistRoot = Join-Path $Root "dist\pudu-transcript-x86_64-windows"
$ReleaseRoot = Join-Path $Root "dist\releases"
$DenoVersion = "2.8.1"
$DenoAsset = "deno-x86_64-pc-windows-msvc.zip"
$DenoSha256 = "5fb5bac71f609fb91ec8960fb290885aadc27eeb22f07a8eca0c3db6be38b11a"
$ColabCommit = "1bdb55b6dc3c6ad2300a62305140e17cb25933d6"
$YtDlpCommit = "d9813a3da6959662841dfb34cad0ee6c07a65d1e"
$YtDlpVersion = "2026.07.12"

if (-not (Test-Path $ColabSidecarPath -PathType Leaf)) {
    throw "No se encontró el sidecar Linux de Colab en '$ColabSidecarPath'. Ejecuta scripts/package-sidecars.sh en Linux o pasa -ColabSidecarPath."
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo no está disponible en PATH."
}
if (-not (Get-Command uv -ErrorAction SilentlyContinue)) {
    throw "uv no está disponible en PATH."
}

function Checkout-Pinned([string]$Url, [string]$Directory, [string]$Commit) {
    if (-not (Test-Path (Join-Path $Directory ".git"))) {
        git clone --filter=blob:none $Url $Directory
    }
    git -C $Directory fetch --depth 1 origin $Commit
    git -C $Directory checkout --detach $Commit
}

$ColabSource = Join-Path $SourceRoot "google-colab-cli"
$YtDlpSource = Join-Path $SourceRoot "yt-dlp"
New-Item -ItemType Directory -Force -Path $SourceRoot, $BuildRoot | Out-Null
Checkout-Pinned "https://github.com/googlecolab/google-colab-cli.git" $ColabSource $ColabCommit
Checkout-Pinned "https://github.com/yt-dlp/yt-dlp.git" $YtDlpSource $YtDlpCommit

$YtBuild = Join-Path $BuildRoot "yt-dlp-windows"
if (Test-Path $YtBuild) { Remove-Item $YtBuild -Recurse -Force }
$YtVenv = Join-Path $YtBuild "venv"
uv venv $YtVenv --python 3.12
$env:UV_PROJECT_ENVIRONMENT = $YtVenv
uv sync --project $YtDlpSource --frozen --no-dev --extra default
uv pip install --python (Join-Path $YtVenv "Scripts\python.exe") pyinstaller
Push-Location $YtDlpSource
try {
    & (Join-Path $YtVenv "Scripts\python.exe") devscripts/update-version.py $YtDlpVersion --channel master --origin yt-dlp/yt-dlp
    & (Join-Path $YtVenv "Scripts\python.exe") devscripts/make_lazy_extractors.py
    & (Join-Path $YtVenv "Scripts\python.exe") -m bundle.pyinstaller --noconfirm --clean --onefile --distpath (Join-Path $YtBuild "dist") --workpath (Join-Path $YtBuild "work")
}
finally {
    Pop-Location
}
$YtBinary = Get-ChildItem (Join-Path $YtBuild "dist") -File | Where-Object { $_.Name -like "yt-dlp*.exe" } | Select-Object -First 1
if (-not $YtBinary) { throw "La compilación de yt-dlp no produjo un ejecutable Windows." }

$DenoBuild = Join-Path $BuildRoot "deno-windows"
if (Test-Path $DenoBuild) { Remove-Item $DenoBuild -Recurse -Force }
New-Item -ItemType Directory -Force -Path $DenoBuild | Out-Null
$DenoZip = Join-Path $DenoBuild $DenoAsset
Invoke-WebRequest "https://github.com/denoland/deno/releases/download/v$DenoVersion/$DenoAsset" -OutFile $DenoZip
if ((Get-FileHash $DenoZip -Algorithm SHA256).Hash.ToLower() -ne $DenoSha256) {
    throw "Checksum inválido para Deno."
}
Expand-Archive $DenoZip -DestinationPath $DenoBuild -Force
Invoke-WebRequest "https://raw.githubusercontent.com/denoland/deno/v$DenoVersion/LICENSE.md" -OutFile (Join-Path $DenoBuild "LICENSE.md")

if (Test-Path $DistRoot) { Remove-Item $DistRoot -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $DistRoot "libexec"), $ReleaseRoot | Out-Null
cargo build --release
Copy-Item (Join-Path $Root "target\release\pudu-transcript.exe") (Join-Path $DistRoot "pudu-transcript.exe")
Copy-Item $YtBinary.FullName (Join-Path $DistRoot "libexec\yt-dlp.exe")
Copy-Item (Join-Path $DenoBuild "deno.exe") (Join-Path $DistRoot "libexec\deno.exe")
Copy-Item $ColabSidecarPath (Join-Path $DistRoot "libexec\colab")
Copy-Item (Join-Path $Root "scripts\install-windows.ps1") (Join-Path $DistRoot "install-windows.ps1")
Copy-Item (Join-Path $ColabSource "LICENSE") (Join-Path $DistRoot "COLAB-CLI-LICENSE")
Copy-Item (Join-Path $YtDlpSource "LICENSE") (Join-Path $DistRoot "YT-DLP-LICENSE")
Copy-Item (Join-Path $YtDlpSource "THIRD_PARTY_LICENSES.txt") (Join-Path $DistRoot "YT-DLP-THIRD-PARTY-LICENSES")
Copy-Item (Join-Path $DenoBuild "LICENSE.md") (Join-Path $DistRoot "DENO-LICENSE")

$Archive = Join-Path $ReleaseRoot "pudu-transcript-x86_64-windows.zip"
if (Test-Path $Archive) { Remove-Item $Archive -Force }
Compress-Archive -Path $DistRoot -DestinationPath $Archive -CompressionLevel Optimal
$Checksum = (Get-FileHash $Archive -Algorithm SHA256).Hash.ToLower()
"$Checksum  $(Split-Path $Archive -Leaf)" | Set-Content (Join-Path $ReleaseRoot "SHA256SUMS-windows")
Write-Host "Windows artifact: $Archive"
