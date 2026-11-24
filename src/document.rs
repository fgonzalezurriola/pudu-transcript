use std::path::Path;
use std::process::{Command, Stdio};

/// Open a transcript using the system's registered text-file application.
pub fn open(path: &Path) -> Result<(), String> {
    // Windows canonicalization adds a device-path prefix that file associations
    // do not consistently accept. Keep a normal absolute path for ShellExecute.
    #[cfg(windows)]
    let path = std::path::absolute(path).map_err(|error| error.to_string())?;
    #[cfg(not(windows))]
    let path = path.canonicalize().map_err(|error| error.to_string())?;
    if !path.is_file() {
        return Err(format!("File not found: {}", path.display()));
    }

    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("powershell.exe");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Start-Process -FilePath $env:PUDU_TRANSCRIPT_DOCUMENT -ErrorAction Stop",
        ]);
        command.env("PUDU_TRANSCRIPT_DOCUMENT", &path);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(&path);
        command
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(&path);
        command
    };

    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}
