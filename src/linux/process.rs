use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{self, Child, Command, Output};

use rustix::process::{Pid, Signal, kill_current_process_group, kill_process_group, setpgid};

/// A program together with whatever it starts, so that all of it can be stopped at once.
#[derive(Debug, Clone, PartialEq)]
pub struct Group(Pid);

impl Group {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        let child = command.process_group(0).spawn()?;
        let group = Self(Pid::from_child(&child));
        Ok((child, group))
    }

    /// Must not be called after waiting for the program, because then the system may give the same
    /// id to another one.
    pub fn stop(&self) {
        let _ = kill_process_group(self.0, Signal::TERM);
    }
}

/// Runs a program that ends by itself. Quitting stops it.
pub fn output(command: &mut Command) -> io::Result<Output> {
    command.output()
}

/// Has to be called before anything else is started.
pub fn prepare() {
    // our own process group, so that quitting also stops whatever we started
    // fails only if we already lead a session, and then the group is ours anyway
    let _ = setpgid(None, None);
}

/// Ends the app and whatever it started.
pub fn quit() -> ! {
    let _ = kill_current_process_group(Signal::TERM);
    process::exit(0)
}

/// Lets the owner run and replace the program.
pub fn make_updatable(program: &Path) -> io::Result<()> {
    fs::set_permissions(program, Permissions::from_mode(0o755))
}
