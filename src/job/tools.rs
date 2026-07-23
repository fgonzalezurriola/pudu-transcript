use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) fn command(name: &str, environment_override: &str) -> Result<Command, String> {
    resolve(name, environment_override)
        .map(Command::new)
        .ok_or_else(|| format!("Could not find `{name}` or its bundled sidecar"))
}

pub(super) fn is_available(name: &str, environment_override: &str, version_arg: &str) -> bool {
    resolve(name, environment_override).is_some_and(|path| {
        Command::new(path)
            .arg(version_arg)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

pub(super) fn resolve(name: &str, environment_override: &str) -> Option<PathBuf> {
    if let Some(path) = env::var_os(environment_override).map(PathBuf::from)
        && is_file(&path)
    {
        return Some(path);
    }

    let executable_name = format!("{name}{}", env::consts::EXE_SUFFIX);

    if let Ok(executable) = env::current_exe()
        && let Some(directory) = executable.parent()
    {
        let bundled = directory.join("libexec").join(&executable_name);
        if is_file(&bundled) {
            return Some(bundled);
        }
    }

    let development = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("sidecars")
        .join(format!("{}-{}", env::consts::ARCH, env::consts::OS))
        .join(&executable_name);
    if is_file(&development) {
        return Some(development);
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
