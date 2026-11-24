/// Run the packaged interactive installer outside the UI thread.
#[cfg(windows)]
pub fn run() -> Result<(), String> {
    use std::process::Command;

    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let directory = executable.parent().ok_or("Missing application directory")?;
    let installer = directory.join("install-windows.ps1");
    if !installer.is_file() {
        return Err(
            "install-windows.ps1 is missing. Extract the complete Windows ZIP first.".to_owned(),
        );
    }
    let distro =
        std::env::var("PUDU_TRANSCRIPT_WSL_DISTRO").unwrap_or_else(|_| "Ubuntu".to_owned());
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(installer)
        .args(["-Distro", &distro, "-SetupWsl", "-Authenticate"])
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("Windows setup did not finish. Follow the instructions in the setup window, then try again.".to_owned())
    }
}

#[cfg(not(windows))]
pub fn run() -> Result<(), String> {
    Err("Windows setup is only available on Windows".to_owned())
}
