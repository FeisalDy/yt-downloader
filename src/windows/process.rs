use std::fs;
use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{self, Child, Command, Output, Stdio};
use std::sync::Arc;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::{Owned, PCWSTR};

use super::{APP_ID, tray};

/// A program together with whatever it starts, so that all of it can be stopped at once.
/// Windows also stops it when the last copy of this is gone, even if the app crashes.
#[derive(Debug, Clone)]
pub struct Group(Arc<OwnedHandle>);

impl PartialEq for Group {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Group {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        let group = Self::new()?;
        // suspended, so that it cannot start anything before it belongs to the group
        let mut child = command.creation_flags((CREATE_NO_WINDOW | CREATE_SUSPENDED).0).spawn()?;
        let added = unsafe { AssignProcessToJobObject(group.handle(), HANDLE(child.as_raw_handle())) };
        if let Err(e) = added.and_then(|()| resume(child.id())) {
            let _ = child.kill();
            return Err(e.into());
        }
        Ok((child, group))
    }

    pub fn stop(&self) {
        let _ = unsafe { TerminateJobObject(self.handle(), 1) };
    }

    fn new() -> io::Result<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null())?;
            let group = Self(Arc::new(OwnedHandle::from_raw_handle(job.0)));
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )?;
            Ok(group)
        }
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

/// Starts the only thread of a program that was started suspended. The standard library does not
/// give access to it, so it has to be looked up.
fn resume(process: u32) -> windows::core::Result<()> {
    let mut thread = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
    unsafe {
        let threads = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?);
        Thread32First(*threads, &mut thread)?;
        while thread.th32OwnerProcessID != process {
            Thread32Next(*threads, &mut thread)?;
        }
        let thread = Owned::new(OpenThread(THREAD_SUSPEND_RESUME, false, thread.th32ThreadID)?);
        if ResumeThread(*thread) == u32::MAX {
            return Err(windows::core::Error::from_thread());
        }
    }
    Ok(())
}

/// Runs a program that ends by itself. Quitting stops it.
pub fn output(command: &mut Command) -> io::Result<Output> {
    let (child, _group) = Group::spawn(command.stdout(Stdio::piped()).stderr(Stdio::piped()))?;
    child.wait_with_output()
}

/// Has to be called before anything else is started.
pub fn prepare() {
    // keeps the window and the shortcut together in the taskbar
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(APP_ID) };
}

/// Ends the app and whatever it started.
pub fn quit() -> ! {
    tray::remove();
    process::exit(0)
}

/// Every program is executable on Windows, but a read-only one could not be updated.
pub fn make_executable(program: &Path) -> io::Result<()> {
    let mut permissions = fs::metadata(program)?.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(program, permissions)
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::time::{Duration, Instant};

    use super::*;

    /// A program that starts another one, which holds on to the output for a minute.
    fn spawn_nested() -> (Child, Group) {
        let mut command = Command::new("cmd");
        command.args(["/c", "echo started & ping -n 60 127.0.0.1"]).stdout(Stdio::piped());
        let (mut child, group) = Group::spawn(&mut command).unwrap();
        child.stdout.as_mut().unwrap().read_exact(&mut [0; 40]).unwrap();
        (child, group)
    }

    fn ends_soon(mut child: Child) {
        let started = Instant::now();
        child.stdout.take().unwrap().read_to_end(&mut Vec::new()).unwrap();
        child.wait().unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn stopping_also_stops_what_the_program_started() {
        let (child, group) = spawn_nested();
        group.stop();
        ends_soon(child);
    }

    #[test]
    fn it_all_stops_when_the_app_ends_without_stopping_it() {
        let (child, group) = spawn_nested();
        drop(group);
        ends_soon(child);
    }

    #[test]
    fn the_output_of_a_program_is_returned() {
        let output = output(Command::new("cmd").args(["/c", "echo out& echo err>&2& exit 3"])).unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(output.stdout, b"out\r\n");
        assert_eq!(output.stderr, b"err\r\n");
    }
}
