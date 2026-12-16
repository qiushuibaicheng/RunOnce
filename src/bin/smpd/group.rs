use std::io;
use tokio::process::Child;

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        mem::size_of,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr,
    };
    use windows_sys::Win32::System::JobObjects::*;

    pub struct Group(OwnedHandle);

    impl Group {
        pub fn attach(child: &Child) -> io::Result<Self> {
            let process = child
                .raw_handle()
                .ok_or_else(|| io::Error::other("Process exited before registration"))?;
            // The script waits for the runner's bootstrap on stdin until assignment succeeds.
            unsafe {
                let raw = CreateJobObjectW(ptr::null(), ptr::null());
                if raw.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let handle = OwnedHandle::from_raw_handle(raw);
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    raw,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                    || AssignProcessToJobObject(raw, process) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self(handle))
            }
        }

        pub fn terminate(&self) -> io::Result<()> {
            if unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        pub fn empty(&self) -> io::Result<bool> {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            if unsafe {
                QueryInformationJobObject(
                    self.0.as_raw_handle(),
                    JobObjectBasicAccountingInformation,
                    (&raw mut info).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    ptr::null_mut(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(info.ActiveProcesses == 0)
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::*;

    pub struct Group(i32);
    impl Group {
        pub fn attach(child: &Child) -> io::Result<Self> {
            let id = child
                .id()
                .ok_or_else(|| io::Error::other("Missing process ID"))?;
            Ok(Self(id as i32))
        }

        fn signal(&self, signal: i32) -> io::Result<bool> {
            // The child is leader of a process group created specifically for this invocation.
            if unsafe { libc::kill(-self.0, signal) } == 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ESRCH) {
                Ok(false)
            } else {
                Err(error)
            }
        }

        pub fn terminate(&self) -> io::Result<()> {
            self.signal(libc::SIGKILL)?;
            Ok(())
        }

        pub fn empty(&self) -> io::Result<bool> {
            Ok(!self.signal(0)?)
        }
    }
}
pub use platform::Group;
