//! Linux: `perf record` measures, `perf script` writes the stacks.

use crate::model::{Function, Profile, Recorder};
use aide_process::{CommandSpec, ProcessHost};

/// Samples in a second; not a round number, so that they do not fall in
/// step with what the program does at regular times.
const RATE: u64 = 199;

/// The command that runs `program` under perf.
pub(crate) fn recording(program: &CommandSpec, data: &str) -> CommandSpec {
    let rate = RATE.to_string();
    // The unwinding tables find the callers without frame pointers.
    let args = ["record", "-q", "-F", &rate, "--call-graph", "dwarf,16384", "-o", data, "--", &program.program];
    CommandSpec { program: "perf".to_string(), args: args.iter().map(|arg| arg.to_string()).chain(program.args.iter().cloned()).collect(), ..program.clone() }
}

pub(crate) fn collect(host: &dyn ProcessHost, data: &str) -> Result<Profile, String> {
    let spec = CommandSpec::new("perf").args(["script", "--no-inline", "-F", "comm,ip,sym", "-i", data]);
    let output = host.capture(&spec).map_err(|error| error.to_string())?;

    if !output.success() {
        return Err(format!("perf script failed: {}", output.stderr.lines().next_back().unwrap_or("no reason given")));
    }

    parse_perf(&output.stdout)
}

/// Reads the output of `perf script -F comm,ip,sym`: the name of the
/// thread, its stack with the innermost function first, an empty line.
pub fn parse_perf(text: &str) -> Result<Profile, String> {
    let mut recorder = Recorder::new("All");
    let mut stack: Vec<Function> = Vec::new();

    for line in text.lines().chain([""]) {
        if line.trim().is_empty() {
            let used = !stack.is_empty();
            recorder.add(stack.iter().rev(), if used { 1_000_000 / RATE } else { 0 });
            stack.clear();
            continue;
        }

        let frame = line.starts_with(char::is_whitespace).then(|| line.trim().split_once(' ')).flatten();
        stack.extend(frame.map(|(_, name)| Function::new(name)));
    }

    recorder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacks_of_perf_become_a_tree() {
        let text = "app \n\t    55d4 app::work::h0123456789abcdef\n\t    55d5 main\n\napp \n\t    55d5 main\n\n";
        let profile = parse_perf(text).unwrap();
        assert_eq!(profile.total(), 2 * (1_000_000 / RATE));
        let hot: Vec<&str> = profile.hot().iter().map(|hot| profile.functions[hot.function].name.as_str()).collect();
        assert_eq!(hot, ["main", "app::work"]);
        assert!(parse_perf("").is_err());
    }

    #[test]
    fn the_program_runs_under_perf_with_its_arguments() {
        let spec = recording(&CommandSpec::new("/w/app").args(["-x"]).cwd("/w"), "/w/p.data");
        assert_eq!(spec.display(), "perf record -q -F 199 --call-graph dwarf,16384 -o /w/p.data -- /w/app -x");
        assert_eq!(spec.cwd.as_deref(), Some("/w"));
    }
}
