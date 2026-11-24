$ErrorActionPreference = "Stop"
$Installer = (Resolve-Path "$PSScriptRoot/../install-windows.ps1").Path
$PowerShell = (Get-Process -Id $PID).Path
$Harness = Join-Path ([IO.Path]::GetTempPath()) ("pudu-setup-test-" + [guid]::NewGuid() + ".ps1")

try {
    # Exercise the real installer's interactive bootstrap without installing WSL.
    @'
function wsl.exe { $global:LASTEXITCODE = 0 }
function Start-Process {
    param($FilePath, $Verb, $ArgumentList, [switch]$Wait, [switch]$PassThru)
    if ($Verb -ne "RunAs") { throw "Expected WSL elevation" }
    if (($ArgumentList -join ' ') -ne '--install --distribution Ubuntu --no-launch') {
        throw "Unexpected WSL installation arguments"
    }
    [pscustomobject]@{ ExitCode = [int]$env:PUDU_SETUP_TEST_EXIT }
}
function Read-Host { param($Prompt) }
& $env:PUDU_SETUP_TEST_INSTALLER -SetupWsl -Distro Ubuntu
exit $LASTEXITCODE
'@ | Set-Content -Encoding UTF8 $Harness

    $env:PUDU_SETUP_TEST_INSTALLER = $Installer
    foreach ($case in @(
        @{ Code = 3010; Message = 'Reinicia Windows y vuelve a pulsar' },
        @{ Code = 1; Message = 'No se pudo instalar WSL' }
    )) {
        $env:PUDU_SETUP_TEST_EXIT = [string]$case.Code
        $output = & $PowerShell -NoProfile -File $Harness 2>&1 | Out-String
        if ($LASTEXITCODE -ne 1 -or ($output -replace '\s+', ' ') -notmatch $case.Message) {
            throw "Setup did not handle exit $($case.Code) correctly: $output"
        }
    }
    Write-Host "Windows setup restart and installation-failure tests passed."
    # The cases exit nonzero on purpose; do not let that fail the CI step.
    $global:LASTEXITCODE = 0
} finally {
    Remove-Item $Harness -ErrorAction SilentlyContinue
    Remove-Item Env:PUDU_SETUP_TEST_INSTALLER, Env:PUDU_SETUP_TEST_EXIT -ErrorAction SilentlyContinue
}
