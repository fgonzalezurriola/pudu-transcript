# Open the desktop app, check that its window appears, and save a screenshot.
param(
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][string]$Screenshot,
    [int]$Seconds = 15
)

$ErrorActionPreference = "Stop"
$Output = New-TemporaryFile
$Errors = New-TemporaryFile
$App = Start-Process -FilePath $Binary -PassThru `
    -RedirectStandardOutput $Output -RedirectStandardError $Errors
try {
    Start-Sleep -Seconds $Seconds
    $App.Refresh()
    if ($App.HasExited) {
        Get-Content $Output, $Errors | Write-Host
        throw "The app exited with code $($App.ExitCode) before showing its window."
    }
    if ($App.MainWindowHandle -eq 0) {
        Get-Content $Output, $Errors | Write-Host
        throw "The app is running but has no window."
    }
    Write-Host "Window: '$($App.MainWindowTitle)'"
    if ($App.MainWindowTitle -ne "Pudu Transcript") {
        throw "Unexpected window title '$($App.MainWindowTitle)'."
    }

    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $Bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $Bitmap = New-Object System.Drawing.Bitmap $Bounds.Width, $Bounds.Height
    $Graphics = [System.Drawing.Graphics]::FromImage($Bitmap)
    $Graphics.CopyFromScreen($Bounds.Location, [System.Drawing.Point]::Empty, $Bounds.Size)
    $Bitmap.Save((Join-Path (Get-Location) $Screenshot), [System.Drawing.Imaging.ImageFormat]::Png)
    $Graphics.Dispose()
    $Bitmap.Dispose()
    Get-Content $Output, $Errors | Write-Host
}
finally {
    if (-not $App.HasExited) { Stop-Process -Id $App.Id -Force }
}
