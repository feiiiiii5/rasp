use std::io::Result;
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus};

#[cfg(unix)]
#[derive(Debug)]
pub(crate) struct ProcessTree {
    leader: std::process::Child,
}

#[cfg(unix)]
impl ProcessTree {
    pub(crate) fn spawn(command: &mut Command) -> Result<Self> {
        use std::os::unix::process::CommandExt as _;
        Self::foreground(command.process_group(0))
    }

    pub(crate) fn foreground(command: &mut Command) -> Result<Self> {
        Ok(Self {
            leader: command.spawn()?,
        })
    }

    pub(crate) fn id(&self) -> u32 {
        self.leader.id()
    }

    pub(crate) const fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.leader.stdin.take()
    }

    pub(crate) const fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.leader.stdout.take()
    }

    pub(crate) const fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.leader.stderr.take()
    }

    pub(crate) fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        self.leader.try_wait()
    }

    pub(crate) fn wait(&mut self) -> Result<ExitStatus> {
        self.leader.wait()
    }

    pub(crate) fn kill(&mut self) {
        kill_group(self.leader.id());
        drop(self.leader.kill());
        drop(self.leader.wait());
    }
}

#[cfg(unix)]
pub(crate) fn kill_group(id: u32) {
    if let Ok(pid) = i32::try_from(id) {
        _ = nix::sys::signal::killpg(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
}

#[cfg(unix)]
pub(crate) fn ask_to_end(id: u32) {
    if let Ok(pid) = i32::try_from(id) {
        _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGTERM,
        );
    }
}

#[cfg(windows)]
#[derive(Debug)]
pub(crate) struct ProcessTree {
    leader: Box<dyn process_wrap::std::ChildWrapper>,
    ends_with_rasp: std::sync::Arc<win32job::Job>,
}

#[cfg(windows)]
#[derive(Debug)]
struct EndWithRasp(std::sync::Arc<win32job::Job>);

#[cfg(windows)]
impl process_wrap::std::CommandWrapper for EndWithRasp {
    fn wrap_child(
        &mut self,
        mut suspended: Box<dyn process_wrap::std::ChildWrapper>,
        _core: &process_wrap::std::CommandWrap,
    ) -> Result<Box<dyn process_wrap::std::ChildWrapper>> {
        use std::os::windows::io::AsRawHandle as _;
        let assigned = suspended
            .process_handle()
            .ok_or_else(|| std::io::Error::other("the child has no process handle"))
            .and_then(|handle| {
                self.0
                    .assign_process(handle.as_raw_handle().addr().cast_signed())
                    .map_err(std::io::Error::other)
            });
        if let Err(error) = assigned {
            drop(suspended.start_kill());
            return Err(error);
        }
        Ok(suspended)
    }
}

#[cfg(windows)]
impl ProcessTree {
    pub(crate) fn spawn(command: &mut Command) -> Result<Self> {
        use process_wrap::std::{CommandWrap, JobObject};
        let mut limits = win32job::ExtendedLimitInfo::new();
        _ = limits.limit_kill_on_job_close();
        let job = win32job::Job::create_with_limit_info(&limits).map_err(std::io::Error::other)?;
        let ends_with_rasp = std::sync::Arc::new(job);
        let mut wrapped = CommandWrap::from(std::mem::replace(command, Command::new("")));
        _ = wrapped
            .wrap(EndWithRasp(std::sync::Arc::clone(&ends_with_rasp)))
            .wrap(JobObject);
        let leader = wrapped.spawn();
        *command = wrapped.into_command();
        Ok(Self {
            leader: leader?,
            ends_with_rasp,
        })
    }

    pub(crate) fn foreground(command: &mut Command) -> Result<Self> {
        Self::spawn(command)
    }

    pub(crate) fn id(&self) -> u32 {
        self.leader.id()
    }

    pub(crate) fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.leader.stdin().take()
    }

    pub(crate) fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.leader.stdout().take()
    }

    pub(crate) fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.leader.stderr().take()
    }

    pub(crate) fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        let status = self.leader.inner_mut().try_wait()?;
        if status.is_some() {
            self.keep_background_processes();
        }
        Ok(status)
    }

    pub(crate) fn wait(&mut self) -> Result<ExitStatus> {
        let status = self.leader.inner_mut().wait()?;
        self.keep_background_processes();
        Ok(status)
    }

    pub(crate) fn kill(&mut self) {
        drop(self.leader.start_kill());
        drop(self.leader.inner_mut().wait());
    }

    pub(crate) fn keep_background_processes(&self) {
        drop(
            self.ends_with_rasp
                .set_extended_limit_info(&win32job::ExtendedLimitInfo::new()),
        );
    }
}
