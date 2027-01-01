//! Pseudo-terminals on Windows: the pseudo-console (ConPTY).

use crate::pty::{command_line, merged_environment, Pty, PtySize};
use crate::spec::CommandSpec;
use std::fs::File;
use std::io::{Error, Read, Result, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, SetConsoleCtrlHandler, COORD, HPCON};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, INFINITE, PROCESS_INFORMATION,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn coord(size: PtySize) -> COORD {
    let side = |cells: u16| cells.clamp(1, i16::MAX as u16) as i16;
    COORD { X: side(size.cols), Y: side(size.rows) }
}

/// A pipe: its reading end and its writing end.
fn pipe() -> Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());

    // SAFETY: both pointers are valid for the call, which fills them.
    if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
        return Err(Error::last_os_error());
    }

    // SAFETY: the call succeeded, so both handles are open and ours.
    Ok(unsafe { (OwnedHandle::from_raw_handle(read), OwnedHandle::from_raw_handle(write)) })
}

/// The list that tells a new process which pseudo-console is its
/// terminal, in memory aligned for it.
fn attribute_list(console: HPCON) -> Result<Vec<usize>> {
    let mut size = 0;
    // SAFETY: with no list the call only reports the size it needs.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
    let mut list = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
    let pointer = list.as_mut_ptr().cast();
    // SAFETY: the list has the size asked for; the pseudo-console is
    // passed by value, as the attribute expects.
    let ready = unsafe {
        InitializeProcThreadAttributeList(pointer, 1, 0, &mut size) != 0
            && UpdateProcThreadAttribute(
                pointer,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console as *const _,
                std::mem::size_of::<HPCON>(),
                null_mut(),
                null(),
            ) != 0
    };

    match ready {
        true => Ok(list),
        false => Err(Error::last_os_error()),
    }
}

/// The variables of the new process, as the block the system takes.
fn environment_block(extra: &[(String, String)]) -> Vec<u16> {
    let current = std::env::vars_os().map(|(name, value)| (name.to_string_lossy().into_owned(), value.to_string_lossy().into_owned())).collect();
    let terminal: Vec<(String, String)> = crate::pty::TERMINAL_ENV.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
    let variables = merged_environment(merged_environment(current, &terminal), extra);
    variables.iter().flat_map(|(name, value)| wide(&format!("{name}={value}"))).chain(std::iter::once(0)).collect()
}

/// A process that was started.
struct Started {
    process: OwnedHandle,
    id: u32,
    /// The first thread, while it is held.
    thread: Option<OwnedHandle>,
}

/// Starts the program attached to the pseudo-console.
fn start(spec: &CommandSpec, program: &str, console: HPCON) -> Result<Started> {
    let mut list = attribute_list(console)?;
    // SAFETY: both are plain data for which all zeroes is a valid value.
    let (mut info, mut process): (STARTUPINFOEXW, PROCESS_INFORMATION) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    info.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    // With the flag and no handles the program gets those of its
    // terminal; without it, it would write to the files AIDE's own
    // output was redirected to.
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.lpAttributeList = list.as_mut_ptr().cast();
    let mut line = wide(&command_line(program, &spec.args));
    let environment = environment_block(&spec.env);
    let folder = spec.cwd.as_ref().map(|cwd| wide(&cwd.replace('/', "\\")));
    let held = if spec.held { CREATE_SUSPENDED } else { 0 };
    let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | held;
    let folder_pointer = folder.as_ref().map_or(null(), |folder| folder.as_ptr());
    // A program started by one that ignores Ctrl+C ignores it too, and so
    // would all that runs in the terminals of an AIDE started that way.
    // SAFETY: no function is passed, only the state of this process changes.
    unsafe { SetConsoleCtrlHandler(None, 0) };
    // SAFETY: every pointer is to a value that lives until the call
    // returns; the command line is writable, as the call requires.
    let started = unsafe {
        CreateProcessW(null(), line.as_mut_ptr(), null(), null(), 0, flags, environment.as_ptr().cast(), folder_pointer, &info.StartupInfo, &mut process)
    };
    let error = Error::last_os_error();
    // SAFETY: the list was initialized by `attribute_list`.
    unsafe { DeleteProcThreadAttributeList(list.as_mut_ptr().cast()) };

    if started == 0 {
        return Err(error);
    }

    // SAFETY: the call succeeded, so both handles are open and ours.
    let (handle, thread) = unsafe { (OwnedHandle::from_raw_handle(process.hProcess), OwnedHandle::from_raw_handle(process.hThread)) };
    Ok(Started { process: handle, id: process.dwProcessId, thread: spec.held.then_some(thread) })
}

pub(crate) struct WinPty {
    /// Closed when the program has exited, which ends the output.
    console: Mutex<Option<HPCON>>,
    started: Started,
    /// Set when the first thread was let go.
    released: AtomicBool,
    ended: AtomicBool,
    output: Mutex<Option<File>>,
    input: Mutex<Option<File>>,
}

/// Starts `program` (a full path) in a new pseudo-console.
pub(crate) fn spawn(spec: &CommandSpec, program: &str, size: PtySize) -> Result<WinPty> {
    let (input_read, input_write) = pipe()?;
    let (output_read, output_write) = pipe()?;
    let mut console: HPCON = 0;
    // SAFETY: the handles are open pipes and `console` is filled by the call.
    let result = unsafe { CreatePseudoConsole(coord(size), input_read.as_raw_handle(), output_write.as_raw_handle(), 0, &mut console) };

    if result < 0 {
        return Err(Error::from_raw_os_error(result));
    }

    // The pseudo-console holds its own copies of these ends.
    drop((input_read, output_write));

    match start(spec, program, console) {
        Ok(started) => Ok(WinPty {
            console: Mutex::new(Some(console)),
            started,
            released: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            output: Mutex::new(Some(output_read.into())),
            input: Mutex::new(Some(input_write.into())),
        }),
        Err(error) => {
            // SAFETY: the pseudo-console was created above and is not used again.
            unsafe { ClosePseudoConsole(console) };
            Err(error)
        }
    }
}

impl WinPty {
    fn close_console(&self) {
        let console = self.console.lock().ok().and_then(|mut console| console.take());

        if let Some(console) = console {
            // SAFETY: taken out of the lock, so it is closed once.
            unsafe { ClosePseudoConsole(console) };
        }
    }
}

fn take<T>(slot: &Mutex<Option<File>>, boxed: impl FnOnce(File) -> T) -> Option<T> {
    slot.lock().ok()?.take().map(boxed)
}

impl Pty for WinPty {
    fn take_output(&self) -> Option<Box<dyn Read + Send>> {
        take(&self.output, |file| Box::new(file) as Box<dyn Read + Send>)
    }

    fn take_input(&self) -> Option<Box<dyn Write + Send>> {
        take(&self.input, |file| Box::new(file) as Box<dyn Write + Send>)
    }

    fn resize(&self, size: PtySize) {
        if let Ok(console) = self.console.lock() {
            if let Some(console) = *console {
                // SAFETY: the pseudo-console is open while it is in the lock.
                unsafe { ResizePseudoConsole(console, coord(size)) };
            }
        }
    }

    fn kill(&self) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }

        crate::tree_win::kill_tree(self.started.id);
        // SAFETY: the process handle is open for as long as `self` lives.
        unsafe { TerminateProcess(self.started.process.as_raw_handle(), 1) };
    }

    fn wait(&self) -> Option<i32> {
        let mut code = 0;
        // SAFETY: the process handle is open for as long as `self` lives.
        let known = unsafe {
            WaitForSingleObject(self.started.process.as_raw_handle(), INFINITE);
            GetExitCodeProcess(self.started.process.as_raw_handle(), &mut code) != 0
        };
        self.ended.store(true, Ordering::SeqCst);
        self.close_console();
        known.then_some(code as i32)
    }

    fn id(&self) -> u32 {
        self.started.id
    }

    fn release(&self) {
        let held = self.started.thread.as_ref().filter(|_| !self.released.swap(true, Ordering::SeqCst));

        if let Some(thread) = held {
            // SAFETY: the thread handle is open for as long as `self` lives.
            unsafe { ResumeThread(thread.as_raw_handle()) };
        }
    }
}

impl Drop for WinPty {
    fn drop(&mut self) {
        self.kill();
        self.close_console();
    }
}
