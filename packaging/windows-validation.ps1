# Shared by the package builder, installer, and tests.
$script:WindowsPackageFiles = @('pudu-transcript.exe', 'install-windows.ps1', 'windows-validation.ps1', 'libexec/colab', 'libexec/colab.build.json', 'libexec/yt-dlp.exe', 'libexec/deno.exe')
function Assert-ColabSidecar {
    param([string]$Binary, [string]$Manifest, [hashtable]$Pins, [string]$EntryPoint, [string]$Requirements)
    if (-not (Test-Path $Binary -PathType Leaf) -or -not (Test-Path $Manifest -PathType Leaf)) {
        throw "Colab binary and build manifest are required. Rebuild with scripts/package-sidecars.sh."
    }
    $Build = Get-Content -Raw $Manifest | ConvertFrom-Json
    $Expected = @{
        schema = 1
        target = 'x86_64-linux'
        source_commit = $Pins['COLAB_CLI_COMMIT']
        colab_version = $Pins['COLAB_BUILD_VERSION']
        python_version = $Pins['PYTHON_BUILD_VERSION']
        pyinstaller_version = $Pins['PYINSTALLER_VERSION']
        sha256 = (Get-FileHash $Binary -Algorithm SHA256).Hash.ToLower()
        entrypoint_sha256 = (Get-FileHash $EntryPoint -Algorithm SHA256).Hash.ToLower()
        requirements_sha256 = (Get-FileHash $Requirements -Algorithm SHA256).Hash.ToLower()
    }
    foreach ($Key in $Expected.Keys) {
        if ($Build.$Key -ne $Expected[$Key]) { throw "Colab build manifest mismatch: $Key" }
    }
    return $Build
}

function Write-WindowsPackageManifest {
    param([string]$Directory, [hashtable]$Pins, $ColabBuild)
    $Files = [ordered]@{}
    foreach ($Name in $script:WindowsPackageFiles) {
        $Files[$Name] = (Get-FileHash (Join-Path $Directory $Name) -Algorithm SHA256).Hash.ToLower()
    }
    $Manifest = [ordered]@{
        schema = 1
        target = 'x86_64-windows'
        colab = $ColabBuild
        yt_dlp_commit = $Pins['YT_DLP_COMMIT']
        yt_dlp_version = $Pins['YT_DLP_VERSION']
        yt_dlp_origin = 'official-release'
        yt_dlp_asset_sha256 = $Pins['YT_DLP_WINDOWS_SHA256']
        deno_asset_sha256 = $Pins['DENO_X86_64_WINDOWS_SHA256']
        deno_version = $Pins['DENO_VERSION']
        python_version = $Pins['PYTHON_BUILD_VERSION']
        pyinstaller_version = $Pins['PYINSTALLER_VERSION']
        files = $Files
    }
    $Manifest | ConvertTo-Json -Depth 8 | Set-Content -Encoding UTF8 (Join-Path $Directory 'build-info.json')
}

function Assert-WindowsPackage {
    param([string]$Directory)
    $Manifest = Get-Content -Raw (Join-Path $Directory 'build-info.json') | ConvertFrom-Json
    if ($Manifest.schema -ne 1 -or $Manifest.target -ne 'x86_64-windows') { throw 'Invalid Windows package manifest' }
    foreach ($Name in $script:WindowsPackageFiles) {
        $Expected = $Manifest.files.$Name
        $Actual = (Get-FileHash (Join-Path $Directory $Name) -Algorithm SHA256).Hash.ToLower()
        if (-not $Expected -or $Actual -ne $Expected) { throw "Package checksum mismatch: $Name" }
    }
}
