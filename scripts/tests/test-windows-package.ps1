$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path "$PSScriptRoot/../..").Path
. (Join-Path $Root 'packaging/windows-validation.ps1')
$Temporary = Join-Path ([IO.Path]::GetTempPath()) ("pudu-package-test-'space " + [guid]::NewGuid())
$Package = Join-Path $Temporary 'package'
$Pins = @{}
Get-Content (Join-Path $Root 'sidecars.lock') | ForEach-Object {
    if ($_ -match '^([A-Z0-9_]+)=(.+)$') { $Pins[$Matches[1]] = $Matches[2] }
}
function Assert-Rejected($Operation, $Message) {
    $Rejected = $false
    try { & $Operation } catch { $Rejected = $true }
    if (-not $Rejected) { throw $Message }
}

try {
    New-Item -ItemType Directory -Force (Join-Path $Package 'libexec') | Out-Null
    foreach ($Name in @('pudu-transcript.exe', 'libexec/colab', 'libexec/yt-dlp.exe', 'libexec/deno.exe')) {
        Set-Content -Encoding ASCII (Join-Path $Package $Name) "fixture $Name"
    }
    Copy-Item (Join-Path $Root 'scripts/install-windows.ps1') (Join-Path $Package 'install-windows.ps1')
    Copy-Item (Join-Path $Root 'packaging/windows-validation.ps1') (Join-Path $Package 'windows-validation.ps1')
    $Colab = Join-Path $Package 'libexec/colab'
    $Manifest = "$Colab.build.json"
    $EntryPoint = Join-Path $Root 'packaging/colab_entry.py'
    $Requirements = Join-Path $Root 'packaging/pyinstaller-requirements.txt'
    $Build = [ordered]@{
        schema = 1
        target = 'x86_64-linux'
        source_commit = $Pins['COLAB_CLI_COMMIT']
        colab_version = $Pins['COLAB_BUILD_VERSION']
        python_version = $Pins['PYTHON_BUILD_VERSION']
        pyinstaller_version = $Pins['PYINSTALLER_VERSION']
        sha256 = (Get-FileHash $Colab -Algorithm SHA256).Hash.ToLower()
        entrypoint_sha256 = (Get-FileHash $EntryPoint -Algorithm SHA256).Hash.ToLower()
        requirements_sha256 = (Get-FileHash $Requirements -Algorithm SHA256).Hash.ToLower()
    }
    $Build | ConvertTo-Json | Set-Content -Encoding UTF8 $Manifest
    $Verified = Assert-ColabSidecar $Colab $Manifest $Pins $EntryPoint $Requirements
    $Build.source_commit = 'wrong-commit'
    $Build | ConvertTo-Json | Set-Content -Encoding UTF8 $Manifest
    Assert-Rejected { Assert-ColabSidecar $Colab $Manifest $Pins $EntryPoint $Requirements } 'An unpinned Colab revision was accepted'
    $Build.source_commit = $Pins['COLAB_CLI_COMMIT']
    $Build | ConvertTo-Json | Set-Content -Encoding UTF8 $Manifest
    Add-Content $Colab 'tampered'
    Assert-Rejected { Assert-ColabSidecar $Colab $Manifest $Pins $EntryPoint $Requirements } 'A modified Colab binary was accepted'
    Set-Content -Encoding ASCII $Colab 'fixture libexec/colab'
    Write-WindowsPackageManifest $Package $Pins $Verified
    Assert-WindowsPackage $Package
    $Archive = Join-Path $Temporary 'package.zip'
    Compress-Archive -Path $Package -DestinationPath $Archive
    $Extracted = Join-Path $Temporary 'extracted'
    Expand-Archive $Archive $Extracted
    Assert-WindowsPackage (Join-Path $Extracted 'package')
    Add-Content (Join-Path $Package 'libexec/yt-dlp.exe') 'tampered'
    Assert-Rejected { Assert-WindowsPackage $Package } 'A modified packaged sidecar was accepted'

    # Exercise the actual installer with fake WSL and shortcut APIs. This
    # verifies copying, stdin scripts, quoted paths, authentication, and repair
    # without installing WSL or contacting Colab on the test machine.
    $Harness = Join-Path $Temporary 'install-test.ps1'
    @'
$ErrorActionPreference = 'Stop'
function wsl.exe {
    $Arguments = $args
    $global:LASTEXITCODE = 0
    if ($Arguments -contains '--list') {
        # Reproduce the NUL bytes observed with Windows PowerShell + wsl.exe.
        return ([string]::Join([char]0, 'Ubuntu'.ToCharArray()) + [char]0)
    }
    if ($Arguments -contains 'wslpath') { return "/mnt/c/Users/O'Connor Test/Pudu/libexec/colab" }
    if ($Arguments -contains 'python3') {
        if ($Arguments[-2] -ne "/mnt/c/Users/O'Connor Test/Pudu/libexec/colab") { throw 'Path was split or quoted incorrectly' }
        $Script = $input | Out-String
        if ($Script -notmatch 'shutil.copyfile' -or $Arguments -notcontains '-') { throw 'Expected script on stdin' }
        $global:CopiedColab = $true
    }
    if ($Arguments -contains 'whoami') { $global:Authenticated = $true }
}
function Read-Host { param($Prompt) }
function New-Object {
    param($ComObject)
    if ($ComObject -ne 'WScript.Shell') { throw 'Unexpected COM request' }
    $Shell = [pscustomobject]@{}
    $Shell | Add-Member ScriptMethod CreateShortcut {
        param($Path)
        $Shortcut = [pscustomobject]@{TargetPath = ''; WorkingDirectory = ''}
        $Shortcut | Add-Member ScriptMethod Save { $global:SavedShortcut = $this.TargetPath }
        return $Shortcut
    }
    return $Shell
}
# Programs is empty on Linux, so let the same mock test run on both platforms.
function Join-Path {
    param([AllowEmptyString()][string]$Path, [string]$ChildPath)
    if (-not $Path) { $Path = $env:PUDU_PACKAGE_TEST_ROOT }
    Microsoft.PowerShell.Management\Join-Path $Path $ChildPath
}
$PreviousDistro = [Environment]::GetEnvironmentVariable('PUDU_TRANSCRIPT_WSL_DISTRO', 'User')
try {
    . (Join-Path $env:PUDU_PACKAGE_TEST_SOURCE 'windows-validation.ps1')
    $InstallDir = Join-Path $env:PUDU_PACKAGE_TEST_ROOT "installed 'copy"
    & (Join-Path $env:PUDU_PACKAGE_TEST_SOURCE 'install-windows.ps1') -InstallDir $InstallDir -SetupWsl -Authenticate
    if (-not $global:CopiedColab -or -not $global:Authenticated) { throw 'Installer skipped Colab copy or authentication' }
    if ($global:SavedShortcut -ne (Join-Path $InstallDir 'pudu-transcript.exe')) { throw 'Shortcut points to the wrong app' }
    Assert-WindowsPackage $InstallDir
    # Repair while the package directory and installed directory are identical.
    & (Join-Path $InstallDir 'install-windows.ps1') -InstallDir $InstallDir -Authenticate
    Assert-WindowsPackage $InstallDir
} finally {
    [Environment]::SetEnvironmentVariable('PUDU_TRANSCRIPT_WSL_DISTRO', $PreviousDistro, 'User')
}
'@ | Set-Content -Encoding UTF8 $Harness
    $env:PUDU_PACKAGE_TEST_ROOT = $Temporary
    $env:PUDU_PACKAGE_TEST_SOURCE = Join-Path $Extracted 'package'
    & (Get-Process -Id $PID).Path -NoProfile -File $Harness
    if ($LASTEXITCODE -ne 0) { throw 'Installer integration test failed' }
    Write-Host 'Windows manifest, archive integrity, installer, authentication, and repair tests passed.'
    # The cases exit nonzero on purpose; do not let that fail the CI step.
    $global:LASTEXITCODE = 0
} finally {
    Remove-Item $Temporary -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item Env:PUDU_PACKAGE_TEST_ROOT, Env:PUDU_PACKAGE_TEST_SOURCE -ErrorAction SilentlyContinue
}
