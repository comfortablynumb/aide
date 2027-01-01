//! One change of a file at a time: into the next commit, out of it, or
//! undone. From the diff of the Git tool window, where a change goes by
//! its number, and from the editor, where it is the one at the caret.

use crate::ide::Ide;
use crate::local_history::Reason;
use crate::menu::{MenuAction, MenuItem};
use crate::util::smallest_edit;
use aide_process::CommandSpec;
use aide_ui::Point;
use aide_vcs::{changes, diff_rows, take_lines, Change, FileState, StatusEntry, Versions};

/// Lines of the old text the menu of a change shows.
const OLD_LINES: usize = 8;
const OLD_WIDTH: usize = 60;
/// How the pointer files of Git LFS begin: what git keeps is not the text.
const LFS: &str = "version https://git-lfs.github.com/";

/// The texts of a file that has changes, as bytes of UTF-8.
struct Texts {
    head: String,
    index: String,
    disk: String,
    /// How git stores it: `100644`, or `100755` for a program.
    mode: String,
}

impl Texts {
    fn versions(&self) -> Versions<'_> {
        Versions { head: &self.head, index: &self.index, disk: &self.disk }
    }
}

/// Whether single changes of a file can be staged: it is in the last
/// commit under the same name, and still there.
pub(crate) fn has_parts(entry: &StatusEntry) -> bool {
    let plain = |state: FileState| matches!(state, FileState::Unchanged | FileState::Modified);
    plain(entry.staged) && plain(entry.unstaged)
}

/// The change that a line of the new text (0-based) belongs to. Lines
/// that were removed belong to the one above the place.
fn change_at(found: &[Change], line: usize) -> Option<&Change> {
    found.iter().find(|change| match change.new.is_empty() {
        true => change.new.start.saturating_sub(1) == line,
        false => change.new.contains(&line),
    })
}

/// The text as it was typed, or why it cannot be worked with.
fn plain(text: String) -> Result<String, String> {
    match text.contains(['\0', '\u{FFFD}']) || text.starts_with(LFS) {
        true => Err("git keeps this file in another form than UTF-8 text; use it as a whole".to_string()),
        false => Ok(text),
    }
}

fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

impl Ide {
    /// Runs git in the top folder of the repository, with text to read.
    pub(crate) fn git_at_root(&self, arguments: &[String], input: Option<&str>) -> Result<String, String> {
        let root = self.vcs.root.as_ref().ok_or("this folder is not in a git repository")?;
        let mut spec = CommandSpec::new("git").args(arguments.iter().cloned()).cwd(root);
        spec.input = input.map(|text| text.as_bytes().to_vec());
        let captured = self.services.processes.capture(&spec).map_err(|error| error.to_string())?;

        match captured.success() {
            true => Ok(captured.stdout),
            false => Err(captured.stderr.trim().to_string()),
        }
    }

    /// A path of the disk from the top folder of the repository.
    pub(crate) fn repository_path(&self, path: &str) -> Result<String, String> {
        let root = self.vcs.root.as_ref().ok_or("this folder is not in a git repository")?;
        let inside = path.strip_prefix(root.as_str()).and_then(|rest| rest.strip_prefix('/'));
        inside.map(str::to_string).ok_or_else(|| format!("{path} is outside the repository"))
    }

    /// The last commit's text of a file.
    fn head_text(&self, inside: &str) -> Result<String, String> {
        plain(self.git_at_root(&args(&["show", "--no-color", &format!("HEAD:{inside}")]), None)?)
    }

    fn part_texts(&self, inside: &str) -> Result<Texts, String> {
        let root = self.vcs.root.clone().unwrap_or_default();
        let listed = self.git_at_root(&args(&["ls-files", "--stage", "--", inside]), None)?;
        // `100644 <id> 0<tab>path`; other stages than 0 are of a conflict.
        let mut fields = listed.split([' ', '\t']);
        let (mode, stage) = (fields.next().filter(|mode| !mode.is_empty()), fields.nth(1));
        let mode = mode.ok_or_else(|| format!("git does not know {inside} yet: stage the whole file"))?;

        if stage != Some("0") {
            return Err(format!("{inside} has a conflict: resolve it first"));
        }

        let disk = self.services.fs.read(&format!("{root}/{inside}")).map_err(|error| error.to_string())?;
        let disk = String::from_utf8(disk).map_err(|_| "Only changes of UTF-8 text are staged one by one")?;
        let index = self.git_at_root(&args(&["show", "--no-color", &format!(":{inside}")]), None)?;
        Ok(Texts { head: self.head_text(inside)?, index: plain(index)?, disk: plain(disk)?, mode: mode.to_string() })
    }

    /// Puts `change` into the next commit, or takes it out.
    fn stage_part(&mut self, inside: &str, (texts, change): (&Texts, &Change), on: bool) -> Result<(), String> {
        let text = texts.versions().index_with(change, on);
        let id = self.git_at_root(&args(&["hash-object", "-w", "--stdin"]), Some(&text))?;
        let entry = format!("{},{},{inside}", texts.mode, id.trim());
        self.git_at_root(&args(&["update-index", "--cacheinfo", &entry]), None)?;
        self.set_status(if on { "The change goes into the next commit" } else { "The change stays out of the next commit" });
        self.vcs_refresh();
        Ok(())
    }

    /// The file whose diff the Git tool window shows and its change
    /// `index`, provided the file is still as it was when it was compared.
    fn shown_change(&mut self, index: usize) -> Result<(String, Texts, Change), String> {
        let diff = &self.vcs.ui.diff;
        let (inside, shown) = diff.path.clone().zip(diff.changes.get(index).cloned()).ok_or("there is no such change")?;
        let texts = self.part_texts(&inside)?;

        if diff_rows(&texts.head, &texts.disk, self.diff_context()) != self.vcs.ui.diff.rows {
            self.vcs.ui.stale = true;
            return Err("The file has changed since; look at the change again".to_string());
        }

        Ok((inside, texts, shown))
    }

    /// The check box of a change in the diff.
    pub(crate) fn toggle_shown_change(&mut self, index: usize) -> Result<(), String> {
        let on = !self.vcs.ui.diff.staged.get(index).copied().ok_or("git does not know this file yet: stage the whole file")?;
        let (inside, texts, change) = self.shown_change(index)?;
        self.stage_part(&inside, (&texts, &change), on)
    }

    /// Undoes one change of the diff, on disk and in the open tab.
    pub(crate) fn rollback_shown_change(&mut self, index: usize) -> Result<(), String> {
        let (inside, texts, change) = self.shown_change(index)?;
        let path = format!("{}/{inside}", self.vcs.root.clone().unwrap_or_default());
        let tab = self.editors.find_path(&path);

        if tab.and_then(|tab| self.editors.document(tab)).is_some_and(|document| document.buffer().is_dirty()) {
            return Err(format!("{inside} has unsaved changes; save it first"));
        }

        self.keep_version(&path, Reason::Git);
        self.services.fs.write(&path, texts.versions().disk_without(&change).as_bytes()).map_err(|error| error.to_string())?;

        if let Some(tab) = tab {
            self.reload_tab(tab);
        }

        self.set_status(format!("Rolled back one change of {inside}"));
        self.vcs_refresh();
        Ok(())
    }

    /// The path and the text of the active file, and that of the last
    /// commit.
    fn active_against_head(&self) -> Result<(String, String, String), String> {
        let document = self.editors.active_document().ok_or("no file is open")?;
        let path = document.path.clone().ok_or("the file has no name yet")?;
        let inside = self.repository_path(&path)?;
        let head = self.head_text(&inside)?;
        let head = head.strip_prefix('\u{FEFF}').unwrap_or(&head).replace("\r\n", "\n");
        Ok((inside, document.buffer().text(), head))
    }

    /// The lines of the active file that differ from the last commit;
    /// all of them when git does not know the file yet.
    pub(crate) fn lines_changed_since_commit(&self) -> Result<Vec<std::ops::Range<usize>>, String> {
        let (_, text, head) = match self.active_against_head() {
            Ok(texts) => texts,
            Err(_) if self.active_is_unversioned() => {
                (String::new(), self.editors.active_document().map(|document| document.buffer().text()).unwrap_or_default(), String::new())
            }
            Err(message) => return Err(message),
        };
        Ok(changes(&head, &text).into_iter().map(|change| change.new).filter(|lines| !lines.is_empty()).collect())
    }

    fn active_is_unversioned(&self) -> bool {
        let path = self.editors.active_document().and_then(|document| document.path.as_deref()).and_then(|path| self.repository_path(path).ok());
        let fresh = |entry: &StatusEntry| [entry.staged, entry.unstaged].iter().any(|state| matches!(state, FileState::Untracked | FileState::Added));
        path.is_some_and(|path| self.vcs.status.entries.iter().any(|entry| entry.path == path && fresh(entry)))
    }

    /// Gives the passage at the caret the text of the last commit. The
    /// file is not saved, so that Undo brings the change back.
    pub fn rollback_change_at_caret(&mut self) -> Result<(), String> {
        let (_, text, head) = self.active_against_head()?;
        let change = change_at(&changes(&head, &text), self.caret_line()).cloned().ok_or("there is no change at the caret")?;
        let rolled = take_lines(&text, change.new.clone(), &head, change.old.clone());
        let index = self.editors.active.ok_or("no file is open")?;
        self.apply_edits_to_tab(index, vec![smallest_edit(&text, &rolled)]).map_err(|error| error.to_string())?;
        self.set_status("Rolled back the change; Undo brings it back");
        Ok(())
    }

    /// Puts the change at the caret into the next commit, or takes it out.
    pub fn stage_change_at_caret(&mut self, on: bool) -> Result<(), String> {
        let document = self.editors.active_document().ok_or("no file is open")?;

        if document.buffer().is_dirty() {
            return Err("Save the file first: git stages what is on disk".to_string());
        }

        let inside = self.repository_path(&document.path.clone().unwrap_or_default())?;
        let texts = self.part_texts(&inside)?;
        let change = change_at(&texts.versions().changes(), self.caret_line()).cloned().ok_or("there is no change at the caret")?;
        self.stage_part(&inside, (&texts, &change), on)
    }

    /// Puts the caret on the next changed passage of the file, or on the
    /// one before; after the last comes the first.
    pub fn go_to_change(&mut self, forward: bool) -> Result<(), String> {
        let path = self.editors.active_document().and_then(|document| document.path.clone()).ok_or("no file is open")?;
        let lines: Vec<usize> = self.vcs.marks.get(&path).into_iter().flatten().map(|mark| mark.line.max(1) - 1).collect();
        let starts: Vec<usize> = lines.iter().enumerate().filter(|(at, line)| *at == 0 || lines[at - 1] + 1 != **line).map(|(_, line)| *line).collect();
        let here = self.caret_line();
        let next = match forward {
            true => starts.iter().find(|start| **start > here).or(starts.first()),
            false => starts.iter().rev().find(|start| **start < here).or(starts.last()),
        };
        let line = *next.ok_or("this file has no change since the last commit")?;
        self.caret_to_line(line);
        Ok(())
    }

    /// A click on the mark of a changed line: what stood there before,
    /// and what can be done with the change.
    pub(crate) fn open_change_menu(&mut self, origin: Point, line: usize) {
        self.focus = crate::ide::Focus::Editor;
        self.caret_to_line(line);
        self.open_mark_menu(origin);
        let old = self.active_against_head().ok().and_then(|(_, text, head)| {
            let change = change_at(&changes(&head, &text), line)?.clone();
            Some(head.lines().skip(change.old.start).take(change.old.len()).map(str::to_string).collect::<Vec<_>>())
        });

        if let Some(menu) = self.menu.as_mut() {
            menu.items.splice(0..0, old_lines(&old.unwrap_or_default()));
        }
    }
}

/// The lines a change replaced, as titles of the menu.
fn old_lines(lines: &[String]) -> Vec<MenuItem> {
    let title = |label: String| MenuItem { label, action: MenuAction::Heading, separated: false, checked: false };
    let shown = lines.iter().take(OLD_LINES).map(|line| title(format!("\u{2212} {}", crate::util::truncate(&line.replace('\t', "    "), OLD_WIDTH))));
    let more = (lines.len() > OLD_LINES).then(|| title(format!("  {} more lines", lines.len() - OLD_LINES)));
    shown.chain(more).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    const HEAD: &str = "one\ntwo\nthree\nfour\n";
    const DISK: &str = "one\nTWO\nthree\nfour\nfive\n";

    fn ide() -> (Ide, Arc<MockProcessHost>) {
        let git = MockProcessHost::new()
            .installed("git")
            .on("git rev-parse", MockRun::ok("/w\n"))
            .on("git status", MockRun::ok("## main\nMM a.txt\n"))
            .on("git diff", MockRun::ok("@@ -2 +2 @@\n-two\n+TWO\n@@ -4,0 +5 @@\n+five\n"))
            .on("git cat-file", MockRun::ok("19\n"))
            .on("git show --no-color HEAD:a.txt", MockRun::ok(HEAD))
            .on("git show --no-color :a.txt", MockRun::ok("one\nTWO\nthree\nfour\n"))
            .on("git ls-files", MockRun::ok("100755 aaaa 0\ta.txt\n"))
            .on("git hash-object", MockRun::ok("beef\n"))
            .on("git update-index", MockRun::ok(""));
        let git = Arc::new(git);
        let mut services = test_services_with(MemoryFs::new().with_file("/w/a.txt", DISK), MockProcessHost::new());
        services.processes = git.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide.dock.show("git");
        ide.vcs_refresh();
        ide.tick();
        ide.tick();
        (ide, git)
    }

    fn stored(git: &MockProcessHost) -> Option<String> {
        let runs = git.runs.lock().unwrap();
        let input = runs.iter().rev().find(|run| run.args[0] == "hash-object")?.input.clone()?;
        String::from_utf8(input).ok()
    }

    #[test]
    fn the_diff_knows_which_changes_are_staged_and_toggles_one() {
        let (mut ide, git) = ide();
        assert_eq!(ide.vcs.ui.diff.staged, [true, false]);
        ide.toggle_shown_change(1).unwrap();
        assert_eq!(stored(&git).as_deref(), Some(DISK), "both are in now");
        ide.tick();
        ide.toggle_shown_change(0).unwrap();
        assert_eq!(stored(&git).as_deref(), Some(HEAD), "the staged one is out again");
        assert!(git.displayed_runs().contains(&"git update-index --cacheinfo 100755,beef,a.txt".to_string()));
    }

    #[test]
    fn a_change_that_was_not_seen_is_left_alone() {
        let (mut ide, git) = ide();
        ide.services.fs.write("/w/a.txt", b"zero\none\nTWO\nthree\nfour\nfive\n").unwrap();
        assert!(ide.toggle_shown_change(1).unwrap_err().contains("changed since"));
        assert!(ide.rollback_shown_change(0).unwrap_err().contains("changed since"));
        assert!(stored(&git).is_none());
    }

    #[test]
    fn one_change_is_rolled_back_on_disk_and_in_the_tab() {
        let (mut ide, _) = ide();
        ide.rollback_shown_change(0).unwrap();
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "one\ntwo\nthree\nfour\nfive\n");
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "one\ntwo\nthree\nfour\nfive\n");
    }

    #[test]
    fn the_change_at_the_caret_is_rolled_back_in_the_text_only() {
        let (mut ide, git) = ide();
        assert!(ide.rollback_change_at_caret().unwrap_err().contains("no change"));
        ide.go_to_change(true).unwrap();
        assert_eq!(ide.caret_line(), 1);
        ide.go_to_change(false).unwrap();
        assert_eq!(ide.caret_line(), 4, "before the first comes the last");
        ide.stage_change_at_caret(true).unwrap();
        assert_eq!(stored(&git).as_deref(), Some(DISK));
        ide.rollback_change_at_caret().unwrap();
        let document = ide.editors.active_document().unwrap();
        assert_eq!((document.buffer().text().as_str(), document.buffer().is_dirty()), ("one\nTWO\nthree\nfour\n", true));
        assert!(ide.stage_change_at_caret(true).unwrap_err().contains("Save the file"));
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), DISK);
    }

    #[test]
    fn long_lines_end_where_the_buttons_of_a_change_begin() {
        let (mut ide, _) = ide();

        for side_by_side in [false, true] {
            assert_eq!(ide.git_side_by_side(), side_by_side);
            ide.tick();
            ide.paint();
            let button = ide.scene.nodes.iter().find(|node| node.label == "Stage change 1").expect("a button").rect;
            let in_row = |text: &&aide_ui::DrawText| text.clip.y == button.y && text.spans.iter().any(|span| span.text.to_lowercase().contains("two"));
            let texts: Vec<_> = ide.scene.texts.iter().filter(|text| text.font == aide_ui::Font::Mono).filter(in_row).collect();
            let free = texts.iter().map(|text| text.clip.right()).fold(0.0, f32::max);
            assert!(!texts.is_empty() && free <= button.x, "{free} {}", button.x);
            ide.toggle_git_sides().unwrap();
        }
    }

    #[test]
    fn the_menu_of_a_mark_shows_what_stood_there() {
        let (mut ide, _) = ide();
        ide.open_change_menu(Point::new(50.0, 50.0), 1);
        let labels: Vec<String> = ide.menu.as_ref().unwrap().items.iter().map(|item| item.label.clone()).collect();
        assert_eq!(labels[..2], ["\u{2212} two", "Roll Back Change"]);
        let long: Vec<String> = (0..12).map(|line| line.to_string()).collect();
        assert_eq!((old_lines(&long).len(), old_lines(&long)[8].label.as_str()), (9, "  4 more lines"));
    }
}
