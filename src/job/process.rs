use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_requested(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub(super) fn check(&self) -> Result<(), String> {
        if self.is_requested() {
            Err("Transcription cancelled".to_owned())
        } else {
            Ok(())
        }
    }
}

/// Capture to files so a verbose process cannot fill a pipe or grow memory
/// without bound while the worker checks for cancellation and deadlines.
pub(super) fn run(
    command: &mut Command,
    input: Option<&str>,
    cancellation: &Cancellation,
    timeout: Duration,
) -> Result<Output, String> {
    cancellation.check()?;
    let mut stdout = tempfile::tempfile().map_err(|error| error.to_string())?;
    let mut stderr = tempfile::tempfile().map_err(|error| error.to_string())?;
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(stdout.try_clone().map_err(|error| error.to_string())?)
        .stderr(stderr.try_clone().map_err(|error| error.to_string())?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW for sidecars.
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    // Do not let a child that never reads its input block cancellation.
    let writer = input.map(|input| {
        let input = input.as_bytes().to_vec();
        let stdin = child.stdin.take();
        thread::spawn(move || {
            stdin
                .ok_or_else(|| "Missing process input".to_owned())?
                .write_all(&input)
                .map_err(|error| error.to_string())
        })
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(error) => {
                terminate(&mut child);
                break Err(error.to_string());
            }
        }
        if cancellation.is_requested() || started.elapsed() >= timeout {
            terminate(&mut child);
            break Err(if cancellation.is_requested() {
                "Transcription cancelled".to_owned()
            } else {
                format!("Process timed out after {} seconds", timeout.as_secs())
            });
        }
        thread::sleep(Duration::from_millis(50));
    };
    if let Some(writer) = writer {
        // The killed process closes stdin, unblocking the writer.
        let input_result = writer
            .join()
            .map_err(|_| "Process input writer failed".to_owned())?;
        if status.as_ref().is_ok_and(std::process::ExitStatus::success) {
            input_result?;
        }
    }
    Ok(Output {
        status: status?,
        stdout: tail(&mut stdout)?,
        stderr: tail(&mut stderr)?,
    })
}

fn tail(file: &mut File) -> Result<Vec<u8>, String> {
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(64 * 1024)))
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

fn terminate(child: &mut Child) {
    // Kill descendants as well as the launcher. A WSL remote runtime is
    // separately stopped by the Colab adapter, using an uncancelled command.
    #[cfg(unix)]
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    #[cfg(windows)]
    let _ = Command::new("taskkill.exe")
        .args(["/PID", &child.id().to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sleeping_command() -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "job::process::tests::sleeping_helper"])
            .env("PUDU_TEST_SLEEP", "1");
        command
    }

    #[test]
    fn sleeping_helper() {
        if std::env::var_os("PUDU_TEST_SLEEP").is_some() {
            thread::sleep(Duration::from_secs(30));
        }
    }

    #[test]
    fn cancellation_interrupts_a_running_process() {
        let cancellation = Cancellation::default();
        let trigger = cancellation.clone();
        let thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            trigger.cancel();
        });
        let started = Instant::now();
        let result = run(
            &mut sleeping_command(),
            None,
            &cancellation,
            Duration::from_mins(1),
        );
        thread.join().unwrap();
        assert_eq!(result.unwrap_err(), "Transcription cancelled");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn deadline_interrupts_a_process_that_never_reads_stdin() {
        let started = Instant::now();
        let result = run(
            &mut sleeping_command(),
            Some(&"x".repeat(1_000_000)),
            &Cancellation::default(),
            Duration::from_millis(100),
        );
        assert!(result.unwrap_err().contains("timed out"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
