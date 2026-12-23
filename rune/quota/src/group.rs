//! A tool and everything it starts, ended together through the system itself. No helper
//! program is looked up for it.

use std::io;
use std::process::{Child, Command};

#[cfg(unix)]
pub struct Group(rustix::process::Pid);

#[cfg(unix)]
impl Group {
    pub fn start(command: &mut Command) -> io::Result<(Child, Group)> {
        use std::os::unix::process::CommandExt;
        let child = command.process_group(0).spawn()?;
        let group = Group(rustix::process::Pid::from_child(&child));
        Ok((child, group))
    }

    /// Whether the tool itself has exited. It stays unreaped, so its number still names this
    /// group and [`Group::end`] can't reach anyone else's.
    pub fn exited(&self, _: &mut Child) -> bool {
        use rustix::process::{WaitId, WaitIdOptions, waitid};
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        !matches!(waitid(WaitId::Pid(self.0), options), Ok(None))
    }

    pub fn end(&self) {
        let _ = rustix::process::kill_process_group(self.0, rustix::process::Signal::KILL);
    }
}

#[cfg(windows)]
pub struct Group(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
#[expect(unsafe_code, reason = "job objects have no safe API in std")]
impl Group {
    pub fn start(command: &mut Command) -> io::Result<(Child, Group)> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

        // SAFETY: no name or attributes; the handle is owned as soon as it is known to be one.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` is a job handle nothing else owns.
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `info` is the structure this class takes, with its own size.
        let set = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        // It starts suspended, so it can't start anything before it is in the job.
        let mut child = command
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .spawn()?;
        // SAFETY: both handles are open for the length of the call.
        let joined =
            unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } != 0;
        let started = if joined {
            resume(child.id())
        } else {
            Err(io::Error::last_os_error())
        };
        if let Err(error) = started {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok((child, Group(job)))
    }

    pub fn exited(&self, child: &mut Child) -> bool {
        !matches!(child.try_wait(), Ok(None))
    }

    pub fn end(&self) {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: the job handle is open.
        unsafe {
            windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0.as_raw_handle(), 1);
        }
    }
}

/// Lets a process started suspended run. std keeps no handle to its one thread, so the thread is
/// found by its owner.
#[cfg(windows)]
#[expect(unsafe_code, reason = "std can't resume a suspended process")]
fn resume(process: u32) -> io::Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};

    // SAFETY: takes no pointers; the handle is owned as soon as it is known to be one.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a snapshot handle nothing else owns.
    let threads = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    // SAFETY: the snapshot is open and `entry` carries its own size, here and below.
    let mut more = unsafe { Thread32First(threads.as_raw_handle(), &mut entry) };
    while more != 0 {
        if entry.th32OwnerProcessID == process {
            // SAFETY: takes no pointers; a null result is checked.
            let raw = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `raw` is a thread handle nothing else owns, open for the call.
            let resumed = unsafe {
                let thread = OwnedHandle::from_raw_handle(raw);
                ResumeThread(thread.as_raw_handle())
            };
            return if resumed == u32::MAX {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            };
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(threads.as_raw_handle(), &mut entry) };
    }
    Err(io::ErrorKind::NotFound.into())
}
