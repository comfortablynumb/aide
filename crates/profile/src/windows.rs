//! Looks at a running program on Windows: stops each thread that is at
//! work for a moment, walks its stack, and asks the debug information of
//! the program (its .pdb file) for the functions at the end.

use crate::model::{Function, Profile, Recorder};
use crate::sampler::Sampler;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
use windows_sys::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_AMD64;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

/// Time between two looks at the program.
const STEP: Duration = Duration::from_millis(4);
/// Looks between two searches for new threads and libraries.
const REFRESH: u32 = 25;
const MAX_DEPTH: usize = 256;
const MAX_NAME: usize = 1024;
/// How far behind the beginning of a function without a known size an
/// address is still taken to be in it.
const NEAR_EXPORT: u64 = 1024;

/// The functions that read debug information must not run twice at the
/// same time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub(crate) struct WindowsSampler;

impl Sampler for WindowsSampler {
    fn watch(&self, pid: u32) -> Result<Profile, String> {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let program = Program::open(pid)?;
        let stacks = program.watch();
        program.profile(&stacks)
    }
}

/// A handle that is closed when it goes.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this module and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

struct Thread {
    handle: Owned,
    /// What it had worked when it was looked at last.
    cycles: u64,
}

impl Thread {
    /// What it worked since the last time.
    fn worked(&mut self) -> u64 {
        let mut cycles = 0;
        // SAFETY: the handle is open and `cycles` can be written.
        let known = unsafe { QueryThreadCycleTime(self.handle.0, &mut cycles) } != 0;
        let worked = if known { cycles.saturating_sub(self.cycles) } else { 0 };
        self.cycles = if known { cycles } else { self.cycles };
        worked
    }
}

/// Cycles spent at each stack of addresses, the innermost first.
type Stacks = HashMap<Vec<u64>, u64>;

/// The processor's state has to begin at a multiple of 16.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// The folder of the program a process runs, where its debug information
/// is; ends with a zero.
fn folder_of(process: &Owned) -> Vec<u16> {
    let mut path = vec![0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: `length` is the size of `path`.
    let known = unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) } != 0;
    path.truncate(if known { length as usize } else { 0 });
    let end = path.iter().rposition(|letter| *letter == u16::from(b'\\')).unwrap_or(0);
    path.truncate(end);
    path.push(0);
    path
}

struct Program {
    pid: u32,
    process: Owned,
}

impl Drop for Program {
    fn drop(&mut self) {
        // SAFETY: the symbols of this process were set up in `open`.
        unsafe { SymCleanup(self.process.0) };
    }
}

impl Program {
    fn open(pid: u32) -> Result<Self, String> {
        let rights = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_SYNCHRONIZE;
        // SAFETY: plain calls; the handle is checked, and the search path
        // ends with a zero. With only the folder of the program in it no
        // symbol server is asked.
        unsafe {
            let process = OpenProcess(rights, 0, pid);

            if process.is_null() {
                return Err("the program ended before it could be measured".to_string());
            }

            let process = Owned(process);
            SymSetOptions(
                SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS | SYMOPT_LOAD_LINES | SYMOPT_FAIL_CRITICAL_ERRORS | SYMOPT_NO_PROMPTS | SYMOPT_IGNORE_NT_SYMPATH,
            );
            let folder = folder_of(&process);

            if SymInitializeW(process.0, folder.as_ptr(), 0) == 0 {
                return Err("the debug information of the program cannot be read".to_string());
            }

            Ok(Self { pid, process })
        }
    }

    fn has_ended(&self) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(self.process.0, 0) == WAIT_OBJECT_0 }
    }

    /// Looks at the program until it ends.
    fn watch(&self) -> Stacks {
        let mut stacks = Stacks::new();
        let mut threads: HashMap<u32, Thread> = HashMap::new();
        let mut round = 0;
        let mut next = Instant::now();

        while !self.has_ended() {
            // At first the program loads its libraries.
            if round % REFRESH == 0 || round < REFRESH {
                self.find_threads(&mut threads);
                // SAFETY: the symbols of the process are set up.
                unsafe { SymRefreshModuleList(self.process.0) };
            }

            for thread in threads.values_mut() {
                let worked = thread.worked();

                if let Some(stack) = (worked > 0).then(|| self.stack_of(thread)).filter(|stack| !stack.is_empty()) {
                    *stacks.entry(stack).or_default() += worked;
                }
            }

            round += 1;
            next = (next + STEP).max(Instant::now());
            std::thread::sleep(next.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)));
        }

        stacks
    }

    fn find_threads(&self, threads: &mut HashMap<u32, Thread>) {
        // SAFETY: the snapshot is checked and closed, and the entry tells
        // its own size.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);

            if snapshot == INVALID_HANDLE_VALUE {
                return;
            }

            let snapshot = Owned(snapshot);
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            let mut more = Thread32First(snapshot.0, &mut entry);
            let mut alive = Vec::new();

            while more != 0 {
                if entry.th32OwnerProcessID == self.pid {
                    alive.push(entry.th32ThreadID);
                }

                more = Thread32Next(snapshot.0, &mut entry);
            }

            threads.retain(|id, _| alive.contains(id));

            for id in alive.into_iter().filter(|id| !threads.contains_key(id)).collect::<Vec<_>>() {
                let handle = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, id);

                if !handle.is_null() {
                    threads.insert(id, Thread { handle: Owned(handle), cycles: 0 });
                }
            }
        }
    }

    /// The addresses on the stack of a thread, which stands still
    /// meanwhile.
    fn stack_of(&self, thread: &Thread) -> Vec<u64> {
        let mut stack = Vec::with_capacity(32);
        // SAFETY: the thread is let go on every way out, the context is
        // aligned as it has to be, and the walk reads the other process
        // through its handle.
        unsafe {
            if SuspendThread(thread.handle.0) == u32::MAX {
                return stack;
            }

            let mut context: Aligned = std::mem::zeroed();
            context.0.ContextFlags = CONTEXT_FULL_AMD64;

            if GetThreadContext(thread.handle.0, &mut context.0) != 0 {
                self.walk(thread, &mut context, &mut stack);
            }

            ResumeThread(thread.handle.0);
        }

        stack
    }

    /// # Safety
    /// The thread has to be suspended.
    unsafe fn walk(&self, thread: &Thread, context: &mut Aligned, stack: &mut Vec<u64>) {
        let mut frame: STACKFRAME64 = std::mem::zeroed();
        let starts = [(&mut frame.AddrPC, context.0.Rip), (&mut frame.AddrFrame, context.0.Rbp), (&mut frame.AddrStack, context.0.Rsp)];

        for (place, value) in starts {
            place.Offset = value;
            place.Mode = AddrModeFlat;
        }

        while stack.len() < MAX_DEPTH {
            let state = std::ptr::from_mut(&mut context.0).cast::<c_void>();
            let machine = u32::from(IMAGE_FILE_MACHINE_AMD64);
            let more =
                StackWalk64(machine, self.process.0, thread.handle.0, &mut frame, state, None, Some(SymFunctionTableAccess64), Some(SymGetModuleBase64), None);

            if more == 0 || frame.AddrPC.Offset == 0 {
                break;
            }

            // A caller stands behind its call: one byte back is inside it.
            stack.push(frame.AddrPC.Offset - u64::from(!stack.is_empty()));
        }
    }

    /// Microseconds the program used the processor.
    fn time_used(&self) -> u64 {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut ended, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is open and all four times can be written.
        let known = unsafe { GetProcessTimes(self.process.0, &mut created, &mut ended, &mut kernel, &mut user) } != 0;
        let value = |time: FILETIME| (u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)) / 10;

        if known {
            value(kernel) + value(user)
        } else {
            0
        }
    }

    /// Names the addresses and puts the tree together.
    fn profile(&self, stacks: &Stacks) -> Result<Profile, String> {
        let mut known: HashMap<u64, Vec<Function>> = HashMap::new();
        let cycles: u64 = stacks.values().sum();
        let time = self.time_used().max(1);
        let mut recorder = Recorder::new("All");

        for (stack, spent) in stacks {
            for address in stack {
                known.entry(*address).or_insert_with(|| self.functions_at(*address));
            }

            let called = stack.iter().rev().flat_map(|address| known[address].iter().rev());
            recorder.add(called, (u128::from(*spent) * u128::from(time) / u128::from(cycles.max(1))) as u64);
        }

        recorder.finish()
    }

    /// The function at an address; before it those that the compiler put
    /// into it, the innermost first.
    fn functions_at(&self, address: u64) -> Vec<Function> {
        let (mut context, mut index) = (0u32, 0u32);
        // SAFETY: the symbols of the process are set up, and both numbers
        // can be written.
        let inlined = unsafe {
            let count = SymAddrIncludeInlineTrace(self.process.0, address);
            let found = count > 0 && SymQueryInlineTrace(self.process.0, address, 0, address, address, &mut context, &mut index) != 0;

            if found {
                count
            } else {
                0
            }
        };
        let context = if inlined > 0 { context } else { 0 };
        let mut found: Vec<Function> = (context..=context + inlined).filter_map(|context| self.function(address, context)).collect();

        if found.is_empty() {
            found.push(Function::new(&self.module_of(address).map_or_else(|| "(unknown)".to_string(), |module| format!("({module})"))));
        }

        found
    }

    fn function(&self, address: u64, context: u32) -> Option<Function> {
        // The name follows the description in memory.
        #[repr(C)]
        struct Symbol {
            info: SYMBOL_INFOW,
            name: [u16; MAX_NAME],
        }
        // SAFETY: the sizes tell how much room there is, and the name is
        // read no further than its length.
        let (name, exported) = unsafe {
            let mut symbol: Symbol = std::mem::zeroed();
            symbol.info.SizeOfStruct = std::mem::size_of::<SYMBOL_INFOW>() as u32;
            symbol.info.MaxNameLen = MAX_NAME as u32;
            let mut offset = 0;

            if SymFromInlineContextW(self.process.0, address, context, &mut offset, &mut symbol.info) == 0 {
                return None;
            }

            let length = (symbol.info.NameLen as usize).min(MAX_NAME - 1);
            let name = std::slice::from_raw_parts(std::ptr::from_ref(&symbol).cast::<u8>().add(std::mem::offset_of!(SYMBOL_INFOW, Name)).cast::<u16>(), length);
            (String::from_utf16_lossy(name).trim_end_matches('\0').to_string(), (symbol.info.Flags & SYMFLAG_EXPORT != 0).then_some(offset))
        };

        // Of a library without debug information only the names it gives
        // away are known. Far behind one of them is something else.
        let name = match (exported, self.module_of(address)) {
            (Some(offset), Some(module)) if offset <= NEAR_EXPORT => format!("{module}!{name}"),
            (Some(_), Some(module)) => format!("({module})"),
            _ => name,
        };
        let function = Function::new(&name);
        Some(match self.line(address, context) {
            Some((file, line)) => function.at(&file, line),
            None => function,
        })
    }

    fn line(&self, address: u64, context: u32) -> Option<(String, usize)> {
        // SAFETY: the description tells its size; the file name ends with
        // a zero and is copied before the next call.
        unsafe {
            let mut line: IMAGEHLP_LINEW64 = std::mem::zeroed();
            line.SizeOfStruct = std::mem::size_of::<IMAGEHLP_LINEW64>() as u32;
            let mut offset = 0;

            if SymGetLineFromInlineContextW(self.process.0, address, context, 0, &mut offset, &mut line) == 0 || line.FileName.is_null() {
                return None;
            }

            let length = (0..).take_while(|at| *line.FileName.add(*at) != 0).count();
            Some((String::from_utf16_lossy(std::slice::from_raw_parts(line.FileName, length)), line.LineNumber as usize))
        }
    }

    fn module_of(&self, address: u64) -> Option<String> {
        // SAFETY: the description tells its size.
        unsafe {
            let mut module: IMAGEHLP_MODULEW64 = std::mem::zeroed();
            module.SizeOfStruct = std::mem::size_of::<IMAGEHLP_MODULEW64>() as u32;
            let known = SymGetModuleInfoW64(self.process.0, address, &mut module) != 0;
            let length = module.ModuleName.iter().take_while(|letter| **letter != 0).count();
            known.then(|| String::from_utf16_lossy(&module.ModuleName[..length]))
        }
    }
}
