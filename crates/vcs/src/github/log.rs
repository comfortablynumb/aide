//! Reads the log of a job, as `gh run view --log` prints it: the job, the
//! step and the time stand before each line, tabs between them.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Plain,
    /// The name of a step, or a command that it ran.
    Title,
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub kind: LogKind,
    /// May hold the codes that colour it.
    pub text: String,
}

/// The line without the time it was written at.
fn without_time(line: &str) -> &str {
    let line = line.trim_start_matches('\u{feff}');
    let is_time = |word: &str| word.len() > 19 && word.ends_with('Z') && word.as_bytes()[10] == b'T' && word.starts_with(|c: char| c.is_ascii_digit());

    match line.split_once(' ') {
        Some((time, text)) if is_time(time) => text,
        None if is_time(line) => "",
        _ => line,
    }
}

/// The line with the paths of the machine that ran the job as they are in
/// the repository `name`: it is checked out in a folder `name/name`.
fn without_folder(text: &str, name: &str) -> String {
    let (mut left, mut rest) = (String::new(), text);
    let folders = ['/', '\\'].map(|separator| format!("{separator}{name}{separator}{name}{separator}"));
    let first = |rest: &str| folders.iter().filter_map(|folder| Some((rest.find(folder.as_str())?, folder.len()))).min();

    while let Some((at, length)) = first(rest) {
        let start = rest[..at].rfind(|c: char| c.is_whitespace() || "\"'`(<[=,".contains(c)).map_or(0, |before| before + 1);
        let path = &rest[start..at];
        let is_whole = path.starts_with(['/', '\\']) || path.starts_with("file:") || path.get(1..2) == Some(":");
        left.push_str(if is_whole { &rest[..start] } else { &rest[..at + length] });
        rest = &rest[at + length..];
    }

    left + rest
}

/// What the line says, without the commands to the program that shows it;
/// `None` for one that is only such a command.
fn said(text: &str) -> Option<(LogKind, &str)> {
    let marked = [
        ("##[group]", LogKind::Title),
        ("##[error]", LogKind::Error),
        ("##[warning]", LogKind::Warning),
        ("##[command]", LogKind::Title),
        ("[command]", LogKind::Title),
        ("##[notice]", LogKind::Plain),
        ("##[debug]", LogKind::Plain),
    ];

    match marked.iter().find_map(|(mark, kind)| Some((*kind, text.strip_prefix(mark)?))) {
        Some(found) => Some(found),
        None if text.starts_with("##[") => None,
        None => Some((LogKind::Plain, text)),
    }
}

/// The lines of a log of the repository `name`, with the name of each step
/// before its first line.
pub fn parse_job_log(log: &str, name: &str) -> Vec<LogLine> {
    let (mut lines, mut step) = (Vec::new(), "");

    for line in log.lines() {
        let mut parts = line.splitn(3, '\t');
        let (of, text) = match (parts.next(), parts.next(), parts.next()) {
            (Some(_), Some(of), Some(text)) => (of, without_time(text)),
            _ => (step, without_time(line)),
        };

        if of != step && of != "UNKNOWN STEP" {
            lines.push(LogLine { kind: LogKind::Title, text: format!("Step: {of}") });
        }

        step = of;
        // A step without a name is called after its command.
        let repeats = |(kind, text): &(LogKind, &str)| *kind == LogKind::Title && *text == step;
        lines.extend(said(text).filter(|line| !repeats(line)).map(|(kind, text)| LogLine { kind, text: without_folder(text, name) }));
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_loses_its_times_and_the_folders_of_the_machine() {
        let log = "Build (macos-latest)\tBuild\t\u{feff}2026-12-21T17:53:49.2029000Z ##[group]Run cargo build --locked\n\
                   Build (macos-latest)\tBuild\t2026-12-21T17:53:49.2138330Z ##[endgroup]\n\
                   Build (macos-latest)\tBuild\t2026-12-21T17:53:55.5008370Z    Compiling text v0.3.0 (/Users/runner/work/aide/aide/crates/text)\n\
                   Build (macos-latest)\tBuild\t2026-12-21T17:54:26.8029110Z   --> crates/app/src/menu.rs:12:5\n\
                   Build (macos-latest)\tBuild\t2026-12-21T17:54:27.0000000Z\n\
                   Build (macos-latest)\tTest\t2026-12-21T17:54:31.1319700Z ##[error]Process completed with exit code 101.\n";
        let shown: Vec<(LogKind, String)> = parse_job_log(log, "aide").into_iter().map(|line| (line.kind, line.text)).collect();
        let line = |kind, text: &str| (kind, text.to_string());
        assert_eq!(
            shown,
            [
                line(LogKind::Title, "Step: Build"),
                line(LogKind::Title, "Run cargo build --locked"),
                line(LogKind::Plain, "   Compiling text v0.3.0 (crates/text)"),
                line(LogKind::Plain, "  --> crates/app/src/menu.rs:12:5"),
                line(LogKind::Plain, ""),
                line(LogKind::Title, "Step: Test"),
                line(LogKind::Error, "Process completed with exit code 101."),
            ]
        );
    }

    #[test]
    fn a_step_called_after_its_command_is_named_once() {
        let log = "lint\tRun cargo fmt\t2026-12-21T17:53:49.2029000Z ##[group]Run cargo fmt\nlint\tRun cargo fmt\t2026-12-21T17:53:50.2029000Z Diff in a.rs\n";
        let shown: Vec<String> = parse_job_log(log, "app").into_iter().map(|line| line.text).collect();
        assert_eq!(shown, ["Step: Run cargo fmt", "Diff in a.rs"]);
    }

    #[test]
    fn only_whole_paths_are_shortened() {
        assert_eq!(without_folder(r"at D:\a\app\app\src\x.ts:3:4, file:///home/runner/work/app/app/y.js:5", "app"), r"at src\x.ts:3:4, y.js:5");
        assert_eq!(without_folder("src/app/app/main.rs and /__w/app/app/z.go:1", "app"), "src/app/app/main.rs and z.go:1");
        assert_eq!(without_folder("nothing here", "app"), "nothing here");
    }

    #[test]
    fn lines_in_another_form_are_taken_as_they_are() {
        let lines = parse_job_log("2026-12-21T17:53:49.2029000Z plain\nno time\n", "app");
        assert_eq!(lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), ["plain", "no time"]);
    }
}
