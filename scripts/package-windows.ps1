param(
    [string]$ColabSidecarPath = "$PSScriptRoot\..\sidecars\x86_64-linux\colab",
    [string]$ColabManifestPath = "",
    [string]$ApplicationBinaryPath = ""
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path "$PSScriptRoot\..").Path
$BuildRoot = Join-Path $Root ".sidecar-build"
$SourceRoot = Join-Path $BuildRoot "sources"
$CacheRoot = Join-Path $Root ".sidecar-src\cache"
$DistRoot = Join-Path $Root "dist\pudu-transcript-x86_64-windows"
$ReleaseRoot = Join-Path $Root "dist\releases"
# Read the same pins as Linux and macOS.
$Pins = @{}
Get-Content (Join-Path $Root "sidecars.lock") | ForEach-Object {
    if ($_ -match '^([A-Z0-9_]+)=(.+)$') { $Pins[$Matches[1]] = $Matches[2] }
}
$DenoVersion = $Pins['DENO_VERSION']
$DenoAsset = "deno-x86_64-pc-windows-msvc.zip"
$DenoSha256 = $Pins['DENO_X86_64_WINDOWS_SHA256']
$ColabCommit = $Pins['COLAB_CLI_COMMIT']
$YtDlpCommit = $Pins['YT_DLP_COMMIT']
$YtDlpVersion = $Pins['YT_DLP_VERSION']

. (Join-Path $Root "packaging/windows-validation.ps1")
if (-not $ColabManifestPath) { $ColabManifestPath = "$ColabSidecarPath.build.json" }
$ColabBuild = Assert-ColabSidecar -Binary $ColabSidecarPath -Manifest $ColabManifestPath -Pins $Pins -EntryPoint (Join-Path $Root "packaging/colab_entry.py") -Requirements (Join-Path $Root "packaging/pyinstaller-requirements.txt")

# PowerShell 5 does not turn native nonzero exit codes into terminating errors.
function Invoke-Native {
    param([string]$Program, [Parameter(ValueFromRemainingArguments = $true)][string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed with exit code $LASTEXITCODE" }
}

if (-not (Test-Path "$ColabSidecarPath.third-party-licenses" -PathType Leaf)) {
    throw "Falta '$ColabSidecarPath.third-party-licenses'. Ejecuta scripts/package-sidecars.sh en Linux."
}
if (-not (Test-Path $ColabSidecarPath -PathType Leaf)) {
    throw "No se encontró el sidecar Linux de Colab en '$ColabSidecarPath'. Ejecuta scripts/package-sidecars.sh en Linux o pasa -ColabSidecarPath."
}
if (-not $ApplicationBinaryPath -and -not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo no está disponible en PATH."
}

function Checkout-Pinned([string]$Url, [string]$Directory, [string]$Commit) {
    $Cache = Join-Path $CacheRoot (Split-Path $Directory -Leaf)
    New-Item -ItemType Directory -Force $CacheRoot | Out-Null
    if (-not (Test-Path (Join-Path $Cache ".git"))) {
        Invoke-Native git clone --filter=blob:none --no-checkout $Url $Cache
    }
    Invoke-Native git -C $Cache fetch --depth 1 origin $Commit
    $Archive = Join-Path $BuildRoot ((Split-Path $Directory -Leaf) + "-source.tar")
    # Keep LF endings so uv.lock matches the hash recorded by the Linux build.
    Invoke-Native git -C $Cache -c core.autocrlf=false -c core.eol=lf archive --format=tar "--output=$Archive" $Commit
    if (Test-Path $Directory) { Remove-Item $Directory -Recurse -Force }
    New-Item -ItemType Directory -Force $Directory | Out-Null
    Invoke-Native tar -xf $Archive -C $Directory
    Set-Content -Encoding ASCII -NoNewline (Join-Path $Directory ".pudu-source-commit") $Commit
}

$ColabSource = Join-Path $SourceRoot "google-colab-cli"
$YtDlpSource = Join-Path $SourceRoot "yt-dlp"
New-Item -ItemType Directory -Force -Path $SourceRoot, $BuildRoot | Out-Null
Checkout-Pinned "https://github.com/googlecolab/google-colab-cli.git" $ColabSource $ColabCommit
Checkout-Pinned "https://github.com/yt-dlp/yt-dlp.git" $YtDlpSource $YtDlpCommit
if ((Get-FileHash (Join-Path $ColabSource "uv.lock") -Algorithm SHA256).Hash.ToLower() -ne $ColabBuild.dependency_lock_sha256) {
    throw "Colab dependency lock does not match the supplied build."
}

# The official Windows asset is pinned by both source revision and checksum.
# This avoids an additional native Python toolchain in the Windows builder.
$YtBuild = Join-Path $BuildRoot "yt-dlp-windows"
New-Item -ItemType Directory -Force $YtBuild | Out-Null
$YtBinary = Join-Path $YtBuild "yt-dlp.exe"
Invoke-WebRequest -UseBasicParsing "https://github.com/yt-dlp/yt-dlp/releases/download/$YtDlpVersion/yt-dlp.exe" -OutFile $YtBinary
if ((Get-FileHash $YtBinary -Algorithm SHA256).Hash.ToLower() -ne $Pins['YT_DLP_WINDOWS_SHA256']) {
    throw "Checksum invalido para yt-dlp Windows."
}

$DenoBuild = Join-Path $BuildRoot "deno-windows"
if (Test-Path $DenoBuild) { Remove-Item $DenoBuild -Recurse -Force }
New-Item -ItemType Directory -Force -Path $DenoBuild | Out-Null
$DenoZip = Join-Path $DenoBuild $DenoAsset
Invoke-WebRequest -UseBasicParsing "https://github.com/denoland/deno/releases/download/v$DenoVersion/$DenoAsset" -OutFile $DenoZip
if ((Get-FileHash $DenoZip -Algorithm SHA256).Hash.ToLower() -ne $DenoSha256) {
    throw "Checksum inválido para Deno."
}
Expand-Archive $DenoZip -DestinationPath $DenoBuild -Force
Invoke-WebRequest -UseBasicParsing "https://raw.githubusercontent.com/denoland/deno/v$DenoVersion/LICENSE.md" -OutFile (Join-Path $DenoBuild "LICENSE.md")

if (Test-Path $DistRoot) { Remove-Item $DistRoot -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $DistRoot "libexec"), $ReleaseRoot | Out-Null
if (-not $ApplicationBinaryPath) {
    Push-Location $Root
    try { Invoke-Native cargo build --release --locked }
    finally { Pop-Location }
    $ApplicationBinaryPath = Join-Path $Root "target/release/pudu-transcript.exe"
}
Copy-Item $ApplicationBinaryPath (Join-Path $DistRoot "pudu-transcript.exe")
Copy-Item $YtBinary (Join-Path $DistRoot "libexec\yt-dlp.exe")
Copy-Item (Join-Path $DenoBuild "deno.exe") (Join-Path $DistRoot "libexec\deno.exe")
Copy-Item $ColabSidecarPath (Join-Path $DistRoot "libexec\colab")
Copy-Item $ColabManifestPath (Join-Path $DistRoot "libexec\colab.build.json")
Copy-Item (Join-Path $Root "scripts\install-windows.ps1") (Join-Path $DistRoot "install-windows.ps1")
Copy-Item (Join-Path $Root "packaging\windows-validation.ps1") (Join-Path $DistRoot "windows-validation.ps1")
Copy-Item (Join-Path $ColabSource "LICENSE") (Join-Path $DistRoot "COLAB-CLI-LICENSE")
Copy-Item (Join-Path $YtDlpSource "LICENSE") (Join-Path $DistRoot "YT-DLP-LICENSE")
Copy-Item (Join-Path $YtDlpSource "THIRD_PARTY_LICENSES.txt") (Join-Path $DistRoot "YT-DLP-THIRD-PARTY-LICENSES")
Copy-Item (Join-Path $DenoBuild "LICENSE.md") (Join-Path $DistRoot "DENO-LICENSE")
Copy-Item "$ColabSidecarPath.third-party-licenses" (Join-Path $DistRoot "COLAB-CLI-THIRD-PARTY-LICENSES")
Copy-Item (Join-Path $Root "LICENSE") (Join-Path $DistRoot "LICENSE")
Push-Location $Root
try {
    Invoke-Native uv run --no-project --python $Pins['PYTHON_BUILD_VERSION'] scripts/third-party-notices.py rust (Join-Path $DistRoot "THIRD-PARTY-LICENSES") --target x86_64-pc-windows-msvc
    Invoke-Native uv run --no-project --python $Pins['PYTHON_BUILD_VERSION'] scripts/third-party-notices.py notice (Join-Path $DistRoot "NOTICE")
}
finally { Pop-Location }

Write-WindowsPackageManifest -Directory $DistRoot -Pins $Pins -ColabBuild $ColabBuild
Assert-WindowsPackage -Directory $DistRoot

$Archive = Join-Path $ReleaseRoot "pudu-transcript-x86_64-windows.zip"
if (Test-Path $Archive) { Remove-Item $Archive -Force }
Compress-Archive -Path $DistRoot -DestinationPath $Archive -CompressionLevel Optimal
$VerifyRoot = Join-Path $BuildRoot "verify-windows-package"
if (Test-Path $VerifyRoot) { Remove-Item $VerifyRoot -Recurse -Force }
Expand-Archive $Archive -DestinationPath $VerifyRoot
Assert-WindowsPackage -Directory (Join-Path $VerifyRoot "pudu-transcript-x86_64-windows")
$Checksum = (Get-FileHash $Archive -Algorithm SHA256).Hash.ToLower()
"$Checksum  $(Split-Path $Archive -Leaf)" | Set-Content (Join-Path $ReleaseRoot "SHA256SUMS-windows")
Write-Host "Windows artifact: $Archive"
