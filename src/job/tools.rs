use super::{Cancellation, process};
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub(super) fn command(name: &str, environment_override: &str) -> Result<Command, String> {
    command_with_env(name, environment_override, &[])
}

pub(super) fn command_with_env(
    name: &str,
    environment_override: &str,
    environment: &[(&str, String)],
) -> Result<Command, String> {
    #[cfg(windows)]
    if name == "colab" {
        let mut command = Command::new("wsl.exe");
        let executable = match env::var_os(environment_override) {
            Some(path) => path_for_colab(Path::new(&path))?,
            None => "/usr/local/lib/pudu-transcript/colab".to_owned(),
        };
        command.args(wsl_arguments(&wsl_distribution(), &executable, environment));
        return Ok(command);
    }

    let path = resolve(name, environment_override)
        .ok_or_else(|| format!("Could not find `{name}` or its bundled sidecar"))?;
    let mut command = Command::new(path);
    command.envs(environment.iter().map(|(key, value)| (*key, value)));
    Ok(command)
}

#[cfg(any(windows, test))]
fn wsl_arguments(
    distribution: &str,
    executable: &str,
    environment: &[(&str, String)],
) -> Vec<String> {
    let mut args = vec![
        "--distribution".to_owned(),
        distribution.to_owned(),
        "--exec".to_owned(),
    ];
    if !environment.is_empty() {
        args.push("env".to_owned());
        args.extend(
            environment
                .iter()
                .map(|(key, value)| format!("{key}={value}")),
        );
    }
    args.push(executable.to_owned());
    args
}

pub(super) fn is_available(name: &str, environment_override: &str, version_arg: &str) -> bool {
    let Ok(mut command) = command(name, environment_override) else {
        return false;
    };
    command.arg(version_arg);
    process::run(
        &mut command,
        None,
        &Cancellation::default(),
        Duration::from_secs(15),
    )
    .is_ok_and(|output| output.status.success())
}

#[cfg(windows)]
pub(super) fn path_for_colab(path: &Path) -> Result<String, String> {
    let mut command = Command::new("wsl.exe");
    command
        .args([
            "--distribution",
            &wsl_distribution(),
            "--exec",
            "wslpath",
            "-a",
            "-u",
        ])
        .arg(path);
    let output = process::run(
        &mut command,
        None,
        &Cancellation::default(),
        Duration::from_secs(15),
    )
    .map_err(|error| format!("Could not convert Windows path for WSL: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Could not convert Windows path for WSL: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map(|value| value.trim().to_owned())
        .map_err(|error| format!("WSL returned an invalid path: {error}"))
}

#[cfg(not(windows))]
pub(super) fn path_for_colab(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("The path is not valid UTF-8: {}", path.display()))
}

pub(super) fn resolve(name: &str, environment_override: &str) -> Option<PathBuf> {
    if let Some(path) = env::var_os(environment_override).map(PathBuf::from)
        && is_file(&path)
    {
        return Some(path);
    }

    #[cfg(windows)]
    let executable_name = if name == "colab" {
        name.to_owned()
    } else {
        format!("{name}{}", env::consts::EXE_SUFFIX)
    };
    #[cfg(not(windows))]
    let executable_name = name.to_owned();

    if let Ok(executable) = env::current_exe()
        && let Some(directory) = executable.parent()
    {
        for bundled in [
            directory.join("libexec").join(&executable_name),
            directory
                .join("..")
                .join("Resources")
                .join("libexec")
                .join(&executable_name),
        ] {
            if is_file(&bundled) {
                return Some(bundled);
            }
        }
    }

    let development_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("sidecars");
    let development_directories = [
        development_root.join(format!("{}-{}", env::consts::ARCH, env::consts::OS)),
        #[cfg(windows)]
        development_root.join(format!("{}-linux", env::consts::ARCH)),
    ];
    for directory in development_directories {
        let development = directory.join(&executable_name);
        if is_file(&development) {
            return Some(development);
        }
    }

    env::var_os("PATH").and_then(|path| {
        env::split_paths(&path)
            .map(|directory| directory.join(&executable_name))
            .find(|candidate| is_file(candidate))
    })
}

fn is_file(path: &Path) -> bool {
    path.metadata().is_ok_and(|metadata| metadata.is_file())
}

#[cfg(windows)]
fn wsl_distribution() -> String {
    env::var("PUDU_TRANSCRIPT_WSL_DISTRO").unwrap_or_else(|_| "Ubuntu".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsl_forwards_environment_inside_the_linux_command() {
        let executable = "/mnt/c/Program Files/colab";
        assert_eq!(
            wsl_arguments(
                "Ubuntu Test",
                executable,
                &[
                    ("TIMEOUT", "150".to_owned()),
                    ("OPTION", "two words".to_owned())
                ]
            ),
            [
                "--distribution",
                "Ubuntu Test",
                "--exec",
                "env",
                "TIMEOUT=150",
                "OPTION=two words",
                executable
            ],
        );
        assert_eq!(
            wsl_arguments("Ubuntu Test", executable, &[]),
            ["--distribution", "Ubuntu Test", "--exec", executable],
        );
    }
}
