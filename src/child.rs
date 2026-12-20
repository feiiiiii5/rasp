use std::process::Command;

const SPAWNED: &str = "RASP_SPAWNED_BY_RASP";

pub(crate) fn rasp() -> std::io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    _ = command.env(SPAWNED, "1");
    Ok(command)
}

#[cfg(target_os = "linux")]
pub(crate) fn end_with_parent() {
    if std::env::var_os(SPAWNED).is_some() {
        _ = nix::sys::prctl::set_pdeathsig(nix::sys::signal::Signal::SIGTERM);
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) const fn end_with_parent() {}
