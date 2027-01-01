//! Questions about what git keeps: the changes that are not committed
//! yet, and the commits. They are read in the background; the question
//! comes into the message field once git has answered.

use super::text::{fenced, paragraphs, LINE_CHARS, MOST_LINES};
use super::Subject;
use crate::git::{load_diff, DiffRequest, GitTab, Loaded};
use crate::ide::Ide;
use crate::util::{count_of, truncate};
use crate::vcs::run_git;
use aide_process::ProcessHost;
use aide_vcs::{parse_numstat, ChangeNode, ChangeRow, Commit, FileState, StatusEntry};
use aide_workspace::FileSystem;

/// Files that are compared one by one, files of a long diff that are
/// listed, and files named in a sentence.
const MOST_READ: usize = 20;
const MOST_LISTED: usize = 60;
const MOST_NAMES: usize = 10;

pub(super) const REVIEW: &str =
    "Review this before I commit it: look for mistakes, cases that are not handled, leftovers of debugging and tests that are missing. \
Read the code around the changes where you need it. Tell me what you find, the most important first, each with its file and line. Do not change anything yet.";
pub(super) const REVIEW_COMMIT: &str =
    "Review this commit: look for mistakes, cases that are not handled and tests that are missing. Read the code around the \
changes where you need it. Tell me what you find, the most important first, each with its file and line. Do not change anything yet.";
pub(super) const EXPLAIN_CHANGE: &str = "Explain what this change does, and say so if something about it looks wrong.";
pub(super) const EXPLAIN_COMMIT: &str = "Explain what this commit changes and why.";

/// The questions that are being read, and why the last one came to
/// nothing.
#[derive(Debug, Default)]
pub(crate) struct Reading {
    pub under_way: usize,
    failed: Option<String>,
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

/// A diff git prints: of the next commit, or of one that is there.
struct DiffOf {
    root: String,
    command: &'static str,
    /// What it is of.
    of: Vec<String>,
}

impl DiffOf {
    fn git(&self, processes: &dyn ProcessHost, form: &str) -> Result<String, String> {
        // Names are not written as numbers, and the message of a commit
        // is told apart from its diff.
        let start = words(&["-c", "core.quotePath=false", self.command, "--no-color", "--no-ext-diff", form]);
        let alone = (self.command == "show").then(|| "--format=".to_string());
        let args: Vec<String> = start.into_iter().chain(alone).chain(self.of.iter().cloned()).collect();
        run_git(processes, &self.root, &args)
    }

    /// The diff, or the files it changes when it is too long; `None` when
    /// there is nothing in it.
    fn read(&self, processes: &dyn ProcessHost) -> Result<Option<String>, String> {
        let files = parse_numstat(&self.git(processes, "--numstat")?);

        if files.is_empty() {
            return Ok(None);
        }

        let changed: usize = files.iter().filter_map(|file| file.lines).map(|(added, removed)| added + removed).sum();
        let diff = if changed <= MOST_LINES { self.git(processes, "--patch")? } else { String::new() };

        if !diff.is_empty() && diff.lines().count() <= MOST_LINES {
            let lines: Vec<String> = diff.lines().map(|line| truncate(line, LINE_CHARS)).collect();
            return Ok(Some(fenced("diff", &lines.join("\n"))));
        }

        let counts = |lines: Option<(usize, usize)>| lines.map_or_else(|| "no text".to_string(), |(added, removed)| format!("+{added} \u{2212}{removed}"));
        let more = files.len().saturating_sub(MOST_LISTED);
        let more = (more > 0).then(|| format!("- and {more} more"));
        let list: Vec<String> = files.iter().take(MOST_LISTED).map(|file| format!("- `{}` ({})", file.path, counts(file.lines))).chain(more).collect();
        let long = format!("The diff is too long to show here: `{}` prints it. It changes {}:", self.prints(), count_of(files.len(), "file", "s"));
        Ok(Some(format!("{long}\n{}", list.join("\n"))))
    }

    /// The command that prints it.
    fn prints(&self) -> String {
        format!("git {} {}", self.command, self.of.join(" "))
    }
}

/// `` `a.rs`, `b.rs` and 3 more``.
fn names(paths: &[&str]) -> String {
    let shown: Vec<String> = paths.iter().take(MOST_NAMES).map(|path| format!("`{path}`")).collect();
    let more = paths.len().saturating_sub(MOST_NAMES);
    format!("{}{}", shown.join(", "), if more > 0 { format!(" and {more} more") } else { String::new() })
}

/// The diffs of `files`; those that do not fit are only named, with
/// `hint` on how to read them.
fn read_changes(processes: &dyn ProcessHost, fs: &dyn FileSystem, files: &[DiffRequest], hint: &str) -> String {
    let (mut shown, mut named, mut room) = (Vec::new(), Vec::new(), MOST_LINES);

    for (number, file) in files.iter().enumerate() {
        let path = file.path.as_str();
        let diff = (room > 0 && number < MOST_READ).then(|| load_diff(processes, fs, file));

        match diff {
            Some(diff) if diff.note.is_some() => shown.push(format!("`{path}`: {}.", diff.note.unwrap_or_default())),
            Some(diff) if diff.rows.len() <= room => {
                room -= diff.rows.len();
                let lines: Vec<String> = diff.as_text().iter().map(|line| truncate(&line.text, LINE_CHARS)).collect();
                shown.push(paragraphs([format!("`{path}`:"), fenced("diff", &lines.join("\n"))]));
            }
            _ => named.push(path),
        }
    }

    let what = if shown.is_empty() { "Too long to show here" } else { "Changed too, but too long to show here" };
    let rest = (!named.is_empty()).then(|| format!("{what}: {}. {hint}", names(&named)));
    paragraphs(shown.into_iter().chain(rest))
}

/// A commit with its message. One that merges is compared with the branch
/// it was made on, since git shows nothing for it otherwise.
fn read_commit(processes: &dyn ProcessHost, root: String, commit: &Commit) -> Result<String, String> {
    let told = run_git(processes, &root, &words(&["show", "--no-patch", "--format=%P%n%B", &commit.hash]))?;
    let (parents, message) = told.split_once('\n').unwrap_or_default();
    let merges = parents.split_whitespace().count() > 1;
    let (kind, options): (&str, &[&str]) = if merges { ("merge commit", &["-m", "--first-parent"]) } else { ("commit", &[]) };
    let of = words(options).into_iter().chain([commit.hash.clone()]).collect();
    let title = format!("The {kind} `{}` of {}, {}:", commit.hash, commit.author, commit.date);
    let change = DiffOf { root, command: "show", of }.read(processes)?.unwrap_or_else(|| "It changes no file.".to_string());
    Ok(paragraphs([title, fenced("", message.trim()), change]))
}

fn is_untracked(entry: &&StatusEntry) -> bool {
    entry.unstaged == FileState::Untracked && entry.staged == FileState::Unchanged
}

impl Ide {
    /// Reads what a question is about in the background, for the agent of
    /// this number, whose page is shown at once: what is typed meanwhile
    /// stays before the question.
    fn read_question(&mut self, agent: usize, question: &str, read: impl FnOnce(&dyn ProcessHost, &dyn FileSystem) -> Result<String, String> + Send + 'static) {
        let question = question.to_string();
        self.vcs.ui.reading.under_way += 1;
        self.show_agent_page();
        self.set_status("Reading what the question is about\u{2026}");
        self.spawn_git_load(move |processes, fs| Loaded::Question(agent, read(processes, fs).map(|text| format!("{text}\n\n{question}"))));
    }

    /// Takes a question that was read.
    pub(crate) fn take_question(&mut self, agent: usize, question: Result<String, String>) {
        self.vcs.ui.reading.under_way = self.vcs.ui.reading.under_way.saturating_sub(1);
        self.write_question(|ide| ide.hand_to(agent, &question?));
    }

    /// Writes a question once what it is about was read, and tells how
    /// that ended.
    pub(crate) fn write_question(&mut self, write: impl FnOnce(&mut Ide) -> Result<(), String>) {
        self.set_status("");
        let done = write(self);
        self.vcs.ui.reading.failed = done.as_ref().err().cloned();
        self.status_of(done);
    }

    /// Whether something a question is about is still being read.
    pub(crate) fn is_reading_question(&self) -> bool {
        self.vcs.ui.reading.under_way > 0 || self.vcs.ui.github.asks
    }

    /// How the last question that had to be read ended.
    pub(crate) fn question_ended(&self) -> Result<(), String> {
        self.vcs.ui.reading.failed.clone().map_or(Ok(()), Err)
    }

    /// What is changed and not in the diff of the next commit, so that
    /// the agent does not miss it there.
    fn left_out(&self, staged: bool) -> String {
        let of = |fits: fn(&&StatusEntry) -> bool| self.vcs.status.entries.iter().filter(fits).map(|entry| entry.path.as_str()).collect::<Vec<_>>();
        let changed = of(|entry| !matches!(entry.unstaged, FileState::Unchanged | FileState::Untracked | FileState::Conflicted));
        let unstaged = changed.into_iter().filter(|_| staged).collect();
        let open: Vec<String> = self.unsaved_tabs().into_iter().filter_map(|index| self.editors.document(index)?.path.clone()).collect();
        let unsaved: Vec<String> = open.iter().filter_map(|path| self.repository_path(path).ok()).collect();
        let said = [
            ("Still in conflict", of(|entry| entry.staged == FileState::Conflicted)),
            ("Changed, but not staged", unstaged),
            ("New, and not followed by git yet", of(is_untracked)),
            ("Changed in the editor, but not saved", unsaved.iter().map(String::as_str).collect()),
        ];
        let lines: Vec<String> = said.iter().filter(|(_, paths)| !paths.is_empty()).map(|(what, paths)| format!("- {what}: {}", names(paths))).collect();

        match lines.is_empty() {
            true => String::new(),
            false => format!("Not in it:\n{}", lines.join("\n")),
        }
    }

    /// How much a review is about, in a few words.
    pub(super) fn commit_asked_about(&self) -> String {
        let entries = &self.vcs.status.entries;

        match self.next_commit() {
            ["HEAD"] => count_of(entries.iter().filter(|entry| !is_untracked(entry)).count(), "changed file", "s"),
            _ => count_of(entries.iter().filter(|entry| entry.staged != FileState::Unchanged).count(), "staged file", "s"),
        }
    }

    /// Asks for a review of what Commit would take.
    pub fn ask_to_review_changes(&mut self) -> Result<(), String> {
        let root = self.vcs.root.clone().ok_or("this folder is not in a git repository")?;
        let of = self.next_commit();

        if self.vcs.ui.amend.is_none() && self.vcs.status.entries.iter().all(|entry| is_untracked(&entry)) {
            return Err("there is nothing to commit".to_string());
        }

        let (what, staged) = match of {
            ["--cached"] => ("The changes that are staged for the next commit", true),
            ["HEAD"] => ("All changes since the last commit", false),
            _ => ("The last commit together with what is staged, as Amend makes it", true),
        };
        let message = self.vcs.ui.message.trim();
        let message = if message.is_empty() { String::new() } else { paragraphs(["The message it is to have:".to_string(), fenced("", message)]) };
        let (title, left_out) = (format!("{what} (`git diff {}`):", of.join(" ")), self.left_out(staged));
        let diff = DiffOf { root, command: "diff", of: words(of) };
        self.read_question(0, REVIEW, move |processes, _| {
            let diff = diff.read(processes)?.ok_or("there is nothing to commit")?;
            Ok(paragraphs([title, diff, left_out, message]))
        });
        Ok(())
    }

    /// The row of the tree of changes that is selected.
    fn row_asked_about(&self) -> Result<ChangeRow, String> {
        self.selected_git_row().ok_or_else(|| "select a changed file in the Git window first".to_string())
    }

    /// Asks `question` about the change of the files selected in the Git
    /// window; an empty one is left to be typed.
    pub fn ask_about_change(&mut self, question: &str) -> Result<(), String> {
        let files = self.diff_requests(&self.row_asked_about()?.key);
        // The one in front changed what the Agent tab lists.
        let (agent, since, hint) = match self.vcs.ui.tab {
            GitTab::Agent => (self.agent.number, "since you started", "Read what you need of it."),
            _ => (0, "since the last commit", "`git diff HEAD -- FILE` prints the change of one, unless git does not follow it yet."),
        };
        let what = if files.len() == 1 { "The change".to_string() } else { format!("The changes of {}", count_of(files.len(), "file", "s")) };
        self.read_question(agent, question, move |processes, fs| Ok(paragraphs([format!("{what} {since}:"), read_changes(processes, fs, &files, hint)])));
        Ok(())
    }

    pub fn ask_to_explain_change(&mut self) -> Result<(), String> {
        self.ask_about_change(EXPLAIN_CHANGE)
    }

    pub fn ask_to_explain_commit(&mut self) -> Result<(), String> {
        self.ask_about_commit(EXPLAIN_COMMIT)
    }

    pub fn ask_to_review_commit(&mut self) -> Result<(), String> {
        self.ask_about_commit(REVIEW_COMMIT)
    }

    /// Asks `question` about the commit selected in the Log tab.
    pub fn ask_about_commit(&mut self, question: &str) -> Result<(), String> {
        let root = self.vcs.root.clone().ok_or("this folder is not in a git repository")?;
        let commit = self.selected_commit().cloned().ok_or("select a commit in the Log tab of the Git window first")?;
        self.read_question(0, question, move |processes, _| read_commit(processes, root, &commit));
        Ok(())
    }

    /// What a question from the list is about, in a few words.
    pub(super) fn place_asked_about(&self, subject: Subject) -> Result<String, String> {
        match subject {
            Subject::Code => self.code_asked_about().map(|code| code.place()),
            Subject::Change => {
                let row = self.row_asked_about()?;
                let path = row.key.strip_prefix("file:").filter(|_| row.node == ChangeNode::File);
                Ok(path.map_or_else(|| format!("{}, {}", row.label, count_of(row.count, "file", "s")), str::to_string))
            }
            Subject::Commit => {
                let commit = self.selected_commit().ok_or("select a commit in the Log tab of the Git window first")?;
                Ok(format!("{} {}", commit.hash, truncate(&commit.subject, 50)))
            }
        }
    }
}
