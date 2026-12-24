//! macOS: the `sample` tool of the system looks at a running program and
//! writes a tree of calls.

use crate::model::{Function, Profile, Recorder};
use aide_process::{CommandSpec, ProcessHost};
use aide_workspace::FileSystem;

/// Milliseconds between two looks, and seconds after which it ends.
const STEP: u64 = 5;
const LONGEST: u64 = 3600;
/// Functions a thread sits in while it waits. `sample` counts those
/// threads too, but they take no time of the processor.
const WAITING: [&str; 16] = [
    "__psynch_cvwait",
    "__psynch_mutexwait",
    "__semwait_signal",
    "__workq_kernreturn",
    "__select",
    "__ulock_wait",
    "__ulock_wait2",
    "__accept",
    "__recvfrom",
    "__wait4",
    "__sigwait",
    "kevent",
    "kevent64",
    "mach_msg2_trap",
    "mach_msg_trap",
    "semaphore_wait_trap",
];

/// Watches the program `pid` until it ends.
pub(crate) fn watch(host: &dyn ProcessHost, fs: &dyn FileSystem, (pid, report): (u32, &str)) -> Result<Profile, String> {
    let numbers = [pid.to_string(), LONGEST.to_string(), STEP.to_string()];
    let spec = CommandSpec::new("sample").args(numbers).args(["-mayDie", "-file", report]);
    let output = host.capture(&spec).map_err(|error| error.to_string())?;
    let text = fs.read_to_string(report).map_err(|_| format!("sample wrote no report: {}", output.stderr.lines().next_back().unwrap_or("no reason given")))?;
    parse_sample(&text)
}

/// A line of the tree: how deep it is, how often it was seen, and the
/// function.
fn line_of(line: &str) -> Option<(usize, u64, Function)> {
    // Marks that lead the eye down stand among the spaces.
    let depth = line.find(|c: char| c.is_ascii_digit())?;

    if !line[..depth].chars().all(|c| matches!(c, ' ' | '+' | '!' | ':' | '|')) {
        return None;
    }

    let (count, rest) = line[depth..].split_once(' ')?;
    let name = rest.trim_start().split("  (in ").next()?;
    let place = rest.rsplit("  ").next().and_then(|place| place.trim().rsplit_once(':'));
    let function = Function::new(name);
    let function = match place.and_then(|(file, line)| Some((file, line.parse().ok()?))) {
        // A bare file name does not tell where the file is.
        Some((file, line)) if file.contains('/') => function.at(file, line),
        _ => function,
    };
    Some((depth, count.parse().ok()?, function))
}

/// Reads the call graph in a report of `sample`.
pub fn parse_sample(text: &str) -> Result<Profile, String> {
    let mut recorder = Recorder::new("All");
    let graph = text.lines().skip_while(|line| !line.starts_with("Call graph:")).skip(1).take_while(|line| !line.trim().is_empty());
    let lines: Vec<(usize, u64, Function)> = graph.filter_map(line_of).collect();
    let mut open: Vec<(usize, &Function)> = Vec::new();

    for (index, (depth, count, function)) in lines.iter().enumerate() {
        open.retain(|(above, _)| above < depth);
        open.push((*depth, function));
        let below = lines[index + 1..].iter().take_while(|(deeper, ..)| deeper > depth);
        let step = below.clone().map(|(deeper, ..)| *deeper).min();
        let called: u64 = below.filter(|(deeper, ..)| Some(*deeper) == step).map(|(_, count, _)| count).sum();
        let own = count.saturating_sub(called);

        // The first line of a tree is the thread.
        if own > 0 && open.len() > 1 && !WAITING.contains(&function.name.as_str()) {
            recorder.add(open.iter().skip(1).map(|(_, function)| *function), own * STEP * 1000);
        }
    }

    recorder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "Analysis of sampling app (pid 5) every 5 milliseconds\nProcess: app [5]\n\nCall graph:\n    10 Thread_1   DispatchQueue_1: com.apple.main-thread  (serial)\n    + 10 start  (in dyld) + 1903  [0x18]\n    +   10 main  (in app) + 40  [0x10]  main.c:12\n    +     7 app::work::h0123456789abcdef  (in app) + 8  [0x11]  /w/src/work.rs:5\n    +     ! 2 step  (in app) + 4  [0x12]\n    +     1 step  (in app) + 4  [0x13]\n    10 Thread_2\n      10 thread_start  (in libsystem_pthread.dylib) + 8  [0x19]\n        10 __psynch_cvwait  (in libsystem_kernel.dylib) + 8  [0x20]\n\nTotal number in stack (recursive counted multiple, when >=5):\n";

    #[test]
    fn the_tree_of_sample_is_read_without_threads_that_wait() {
        let profile = parse_sample(REPORT).unwrap();
        assert_eq!(profile.total(), 10 * STEP * 1000);
        let hot: Vec<(&str, u64)> = profile.hot().iter().map(|hot| (profile.functions[hot.function].name.as_str(), hot.own / 5000)).collect();
        assert_eq!(hot, [("app::work", 5), ("step", 3), ("main", 2), ("start", 0)]);
        let work = profile.functions.iter().find(|function| function.name == "app::work").unwrap();
        assert_eq!((work.file.as_deref(), work.line), (Some("/w/src/work.rs"), Some(5)));
    }
}
