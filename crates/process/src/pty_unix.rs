//! Pseudo-terminals on Unix systems.

use crate::pty::{Pty, PtySize};
use std::fs::File;
use std::io::{Error, Read, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const WAIT_POLL: Duration = Duration::from_millis(15);

fn checked(result: libc::c_int) -> Result<()> {
    match result < 0 {
        true => Err(Error::last_os_error()),
        false => Ok(()),
    }
}

/// Tells the terminal behind `fd` its size.
#[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
fn set_size(fd: libc::c_int, size: PtySize) -> Result<()> {
    let window = libc::winsize { ws_row: size.rows.max(1), ws_col: size.cols.max(1), ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: `fd` is an open terminal and `window` lives through the call.
    checked(unsafe { libc::ioctl(fd, libc::TIOCSWINSZ as _, &window) })
}

/// Opens a pseudo-terminal: the end AIDE keeps and the end the program
/// gets as its terminal. Neither is passed on to programs by accident.
fn open() -> Result<(OwnedFd, OwnedFd)> {
    let (mut master, mut slave) = (0, 0);
    // SAFETY: both pointers are valid; the name and settings are not asked for.
    checked(unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) })?;
    // SAFETY: the call succeeded, so both descriptors are open and ours.
    let ends = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };

    for end in [&ends.0, &ends.1] {
        // SAFETY: the descriptor is open.
        checked(unsafe { libc::fcntl(end.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) })?;
    }

    Ok(ends)
}

/// Makes the program the leader of a new session whose terminal is its
/// standard input. Runs in the new process before the program starts.
#[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
fn take_terminal() -> Result<()> {
    // SAFETY: both calls only change the state of the calling process.
    unsafe {
        checked(libc::setsid())?;
        checked(libc::ioctl(0, libc::TIOCSCTTY as _, 0))
    }
}

pub(crate) struct UnixPty {
    master: OwnedFd,
    child: Mutex<std::process::Child>,
    id: u32,
    /// The program was waited for: its id may belong to another by now.
    ended: AtomicBool,
    output: Mutex<Option<File>>,
    input: Mutex<Option<File>>,
}

/// Starts `command` with a new pseudo-terminal as its terminal.
pub(crate) fn spawn(mut command: Command, size: PtySize) -> Result<UnixPty> {
    let (master, slave) = open()?;
    set_size(master.as_raw_fd(), size)?;
    command.stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave));
    command.envs(crate::pty::TERMINAL_ENV);
    // SAFETY: `take_terminal` only makes system calls that are allowed
    // between the fork and the start of the program.
    unsafe { command.pre_exec(take_terminal) };
    let child = command.spawn()?;
    // The command holds the program's end: while it is open here the
    // output would never end.
    drop(command);
    let (output, input) = (File::from(master.try_clone()?), File::from(master.try_clone()?));
    Ok(UnixPty {
        master,
        id: child.id(),
        child: Mutex::new(child),
        ended: AtomicBool::new(false),
        output: Mutex::new(Some(output)),
        input: Mutex::new(Some(input)),
    })
}

fn take<T>(slot: &Mutex<Option<File>>, boxed: impl FnOnce(File) -> T) -> Option<T> {
    slot.lock().ok()?.take().map(boxed)
}

impl Pty for UnixPty {
    fn take_output(&self) -> Option<Box<dyn Read + Send>> {
        take(&self.output, |file| Box::new(file) as Box<dyn Read + Send>)
    }

    fn take_input(&self) -> Option<Box<dyn Write + Send>> {
        take(&self.input, |file| Box::new(file) as Box<dyn Write + Send>)
    }

    fn resize(&self, size: PtySize) {
        let _ = set_size(self.master.as_raw_fd(), size);
    }

    /// The program leads its own process group: the hang-up reaches
    /// what it started too.
    fn kill(&self) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }

        // SAFETY: signals a process group by the id of a child of ours.
        unsafe { libc::killpg(self.id as libc::pid_t, libc::SIGHUP) };

        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }

    /// Polls instead of blocking inside the lock, so `kill` stays possible.
    fn wait(&self) -> Option<i32> {
        loop {
            let state = self.child.lock().ok().map(|mut child| child.try_wait());

            match state {
                Some(Ok(Some(status))) => {
                    self.ended.store(true, Ordering::SeqCst);
                    return status.code();
                }
                Some(Ok(None)) => std::thread::sleep(WAIT_POLL),
                _ => return None,
            }
        }
    }

    fn id(&self) -> u32 {
        self.id
    }
}

impl Drop for UnixPty {
    fn drop(&mut self) {
        self.kill();
    }
}
