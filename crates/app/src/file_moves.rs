//! Files that get another name or folder: what names them follows. The
//! `#include` lines of C and C++ are corrected here; for a module of Rust
//! rust-analyzer is asked first, which knows every path that uses it, and
//! without it the `mod` line is changed.

use crate::ide::Ide;
use crate::local_history::Reason;
use crate::replace_files::with_edits;
use crate::tabs::DocId;
use crate::util::count_of;
use aide_lang_c::Moved;
use aide_lang_rust::{declaring_files, module_name, rename_module};
use aide_lsp::{FileEdits, Pending, Request};
use aide_text::{Edit, Rope};
use aide_workspace::{extension_of, file_name_of, parent_of, FileSystem, Paths};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// How long rust-analyzer may take before the file is renamed without it.
const PATIENCE_MS: u64 = 3000;
const C_FAMILY: [&str; 13] = ["c", "h", "cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx", "h++", "inl", "ipp", "m"];

type ByteEdits = Vec<(Range<usize>, String)>;

/// A rename that waits for the edits of the language server.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    from: String,
    to: String,
    request: u64,
    until_ms: u64,
}

/// The files that have to be corrected, found on another thread.
struct Search {
    moved: Arc<Moved>,
    found: Receiver<Vec<String>>,
}

#[derive(Default)]
pub struct FileMoves {
    asked: Option<Asked>,
    search: Option<Search>,
    /// Documents that are saved once what names the file was changed.
    saves: Vec<DocId>,
}

impl FileMoves {
    /// Whether a rename waits for the language server.
    pub(crate) fn is_waiting(&self) -> bool {
        self.asked.is_some()
    }
}

pub(crate) fn is_c_family(path: &str) -> bool {
    C_FAMILY.contains(&extension_of(path).as_str())
}

/// The files whose includes have to change; `open` is the text of those
/// that are being edited.
fn affected(fs: &dyn FileSystem, (paths, open): (&Paths, &HashMap<String, String>), (moved, name): (&Moved, &str)) -> Vec<String> {
    let concerns = |path: &&str| {
        let read = || fs.read(path).map(|bytes| aide_workspace::decode(bytes).0).unwrap_or_default();
        let text = open.get(*path).cloned().unwrap_or_else(read);
        // Most files do not even have the name in them.
        (text.contains(name) || moved.came_to(path)) && !moved.edits(path, &text, &|path| fs.is_file(path)).is_empty()
    };
    paths.files().filter(|path| is_c_family(path)).filter(concerns).map(str::to_string).collect()
}

impl Ide {
    /// Gives a file or folder another path. What names it follows, some
    /// of it after a moment.
    pub(crate) fn move_path(&mut self, from: &str, to: &str) -> Result<(), String> {
        if self.editors.moves.asked.is_some() {
            return Err("another file is being renamed".to_string());
        }

        match self.ask_about_module(from, to) {
            true => Ok(()),
            false => {
                let done = self.relocate(from, to).map(|_| self.follow_module(from, to));
                self.save_followed();
                done
            }
        }
    }

    /// The same for a file that is named by what was renamed in the text:
    /// open files that change with it are saved, unless they had other
    /// unsaved changes.
    pub(crate) fn move_path_and_save(&mut self, from: &str, to: &str) -> Result<(), String> {
        let clean = |index: &usize| self.editors.document(*index).is_some_and(|document| !document.buffer().is_dirty());
        self.editors.moves.saves = (0..self.editors.tabs.len()).filter(clean).map(|index| self.editors.tabs[index].doc).collect();
        self.move_path(from, to)
    }

    fn save_followed(&mut self) {
        let docs = std::mem::take(&mut self.editors.moves.saves);
        let changed = |doc: &DocId| self.editors.documents.get(doc).is_some_and(|document| document.buffer().is_dirty());
        let docs: Vec<DocId> = docs.into_iter().filter(changed).collect();
        self.save_documents(&docs);
    }

    /// The old and the new name of a module that keeps its folder.
    fn renamed_module(&self, from: &str, to: &str) -> Option<(String, String)> {
        let is_folder = self.is_folder(from) || self.is_folder(to);
        let (old, new) = (module_name(from, is_folder)?, module_name(to, is_folder)?);
        (parent_of(from) == parent_of(to)).then(|| (old.to_string(), new.to_string()))
    }

    /// Asks rust-analyzer what changes with a module; false when it is
    /// no module or nobody can be asked.
    fn ask_about_module(&mut self, from: &str, to: &str) -> bool {
        let is_module = self.renamed_module(from, to).is_some() && (!self.is_folder(from) || self.services.fs.is_file(&format!("{from}/mod.rs")));
        let request = is_module.then(|| self.ask_server("rust", Request::RenameFiles, (from, aide_lsp::rename_file(from, to)))).flatten();
        self.editors.moves.asked =
            request.map(|request| Asked { from: from.to_string(), to: to.to_string(), request, until_ms: self.services.clock.now_ms() + PATIENCE_MS });
        self.editors.moves.asked.is_some()
    }

    /// The server answered, or cannot; false when it was asked for
    /// something else.
    pub(crate) fn rename_answered(&mut self, pending: &Pending, files: &[FileEdits]) -> bool {
        if pending.request != Request::RenameFiles {
            return false;
        }

        if let Some(asked) = self.editors.moves.asked.take_if(|asked| asked.request == pending.id) {
            self.finish_module(&asked, files);
        }

        true
    }

    /// Renames without the server when it takes too long, and corrects
    /// the includes that were found.
    pub(crate) fn file_moves_tick(&mut self) {
        let now = self.services.clock.now_ms();

        if let Some(asked) = self.editors.moves.asked.take_if(|asked| asked.until_ms <= now) {
            self.finish_module(&asked, &[]);
        }

        let found = self.editors.moves.search.as_ref().and_then(|search| search.found.try_recv().ok());

        if let Some((search, found)) = found.and_then(|found| Some((self.editors.moves.search.take()?, found))) {
            self.correct_includes(&search.moved, &found);
        }
    }

    fn finish_module(&mut self, asked: &Asked, files: &[FileEdits]) {
        let files: Vec<&FileEdits> = files.iter().filter(|file| !file.edits.is_empty()).collect();
        let written = files.iter().map(|file| self.rewrite(&file.path, |text| server_edits(text, file))).filter(Result::is_ok).count();

        if let Err(error) = self.relocate(&asked.from, &asked.to) {
            return self.set_status(error);
        }

        if written > 0 {
            self.rename_submodules(&asked.from, &asked.to);
        } else {
            self.follow_module(&asked.from, &asked.to);
        }

        self.save_followed();

        if written > 0 {
            self.report_followed(&asked.to, written);
        }
    }

    /// The `mod` line of a renamed module, where no server changed it.
    fn follow_module(&mut self, from: &str, to: &str) {
        let Some((old, new)) = self.renamed_module(from, to) else {
            return;
        };
        let folder = parent_of(from).unwrap_or_default();
        let declaring: Vec<String> = declaring_files(folder).into_iter().filter(|file| self.services.fs.is_file(file)).collect();
        let written = declaring.iter().map(|file| self.rewrite(file, |text| rename_module(text, &old, &new))).filter(|done| *done == Ok(true)).count();

        if written > 0 {
            self.rename_submodules(from, to);
            self.report_followed(to, written);
        }
    }

    /// The modules inside `shapes.rs` are in the folder `shapes`.
    fn rename_submodules(&mut self, from: &str, to: &str) {
        let folder = |path: &str| path.strip_suffix(".rs").map(str::to_string);

        if let Some((from, to)) = folder(from).zip(folder(to)).filter(|(from, to)| self.is_folder(from) && !self.services.fs.exists(to)) {
            if let Err(error) = self.relocate(&from, &to) {
                self.set_status(error);
            }
        }
    }

    fn report_followed(&mut self, to: &str, files: usize) {
        self.set_status(format!("{} is in place; what names it was changed in {}", file_name_of(to), count_of(files, "file", "s")));
        self.lsp_sync();
        self.vcs_refresh();
        self.request_redraw();
    }

    /// Looks for the includes that have to change, on another thread:
    /// every C file of the project is read.
    pub(crate) fn follow_includes(&mut self, (from, to): (&str, &str), files: Vec<String>) {
        let files: Vec<String> = files.into_iter().filter(|file| is_c_family(file)).collect();
        let Some(paths) = self.workspace.as_ref().map(|workspace| workspace.index.snapshot()).filter(|_| !files.is_empty()) else {
            return;
        };
        let (moved, name) = (Arc::new(Moved::new(from, to, files)), file_name_of(from).to_string());
        let open = |document: &aide_editor::Document| Some((document.path.clone().filter(|path| is_c_family(path))?, document.rope().to_string()));
        let open: HashMap<String, String> = self.editors.documents().filter_map(open).collect();
        let (sender, found) = channel();
        let (fs, waker, search) = (self.services.fs.clone(), self.waker.clone(), moved.clone());
        self.editors.moves.search = Some(Search { moved, found });
        self.services.background.spawn(Box::new(move || {
            let _ = sender.send(affected(fs.as_ref(), (&paths, &open), (&search, &name)));
            waker();
        }));
    }

    fn correct_includes(&mut self, moved: &Moved, files: &[String]) {
        let fs = self.services.fs.clone();
        let written =
            files.iter().map(|file| self.rewrite(file, |text| moved.edits(file, text, &|path| fs.is_file(path)))).filter(|done| *done == Ok(true)).count();

        if let Some(last) = files.last().filter(|_| written > 0) {
            let what = if written == 1 { file_name_of(last).to_string() } else { count_of(written, "file", "s") };
            self.set_status(format!("Corrected the #include lines of {what}"));
            self.lsp_sync();
            self.vcs_refresh();
            self.request_redraw();
        }
    }

    /// Changes a file: in its tab, where that can be undone, or on disk.
    /// Returns whether there was something to change.
    fn rewrite(&mut self, path: &str, edits: impl Fn(&str) -> ByteEdits) -> Result<bool, String> {
        if let Some(index) = self.editors.find_path(path) {
            let rope = self.editors.document(index).ok_or("the tab is gone")?.rope();
            let place = |(range, new): (Range<usize>, String)| Edit::new(rope.byte_to_char(range.start), rope.byte_to_char(range.end), new);
            let edits: Vec<Edit> = edits(&rope.to_string()).into_iter().map(place).collect();
            let any = !edits.is_empty();
            return if any { self.apply_edits_to_tab(index, edits).map(|_| true).map_err(|error| error.to_string()) } else { Ok(false) };
        }

        let (text, encoding) = self.read_file(path).map_err(|error| error.to_string())?;
        let edits = edits(&text);

        if edits.is_empty() {
            return Ok(false);
        }

        let (bytes, _) = encoding.encode_or_utf8(&with_edits(&text, &edits));
        self.keep_version(path, Reason::Renamed);
        self.services.fs.write(path, &bytes).map(|()| true).map_err(|error| error.to_string())
    }
}

/// What the server wants changed, in bytes of `text`.
fn server_edits(text: &str, file: &FileEdits) -> ByteEdits {
    let rope = Rope::from_str(text);
    let byte = |position: aide_lsp::LspPosition| rope.char_to_byte(position.to_offset(&rope));
    let mut edits: ByteEdits = file.edits.iter().map(|edit| (byte(edit.range.start)..byte(edit.range.end), edit.text.clone())).collect();
    edits.sort_by_key(|(range, _)| range.start);
    edits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_lsp::{LspPosition, LspRange, TextEdit};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new()
            .with_file("/w/src/main.rs", "mod shapes;\nfn main() { shapes::area(); }\n")
            .with_file("/w/src/shapes.rs", "mod round;\n")
            .with_file("/w/src/shapes/round.rs", "")
            .with_file("/w/c/stats.h", "")
            .with_file("/w/c/stats.c", "#include \"stats.h\"\n")
            .with_file("/w/c/main.c", "#include \"stats.h\"\r\nint x;\r\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide
    }

    fn rename(ide: &mut Ide, path: &str, name: &str) {
        ide.tree.selected = Some(path.to_string());
        ide.rename_in_tree(name).unwrap();
        ide.file_moves_tick();
    }

    fn on_disk(ide: &Ide, path: &str) -> String {
        ide.services.fs.read_to_string(path).unwrap()
    }

    #[test]
    fn includes_follow_a_header() {
        let mut ide = ide();
        ide.open_file("/w/c/stats.c").unwrap();
        rename(&mut ide, "/w/c/stats.h", "numbers.h");
        assert_eq!(on_disk(&ide, "/w/c/main.c"), "#include \"numbers.h\"\r\nint x;\r\n", "line ends stay");
        assert_eq!(ide.rope_of("/w/c/stats.c").unwrap().to_string(), "#include \"numbers.h\"\n");
        assert_eq!(on_disk(&ide, "/w/c/stats.c"), "#include \"stats.h\"\n", "an open file is changed in its tab");
        assert_eq!(ide.status, "Corrected the #include lines of 2 files");
    }

    #[test]
    fn a_module_takes_its_line_and_its_folder_along() {
        let mut ide = ide();
        rename(&mut ide, "/w/src/shapes.rs", "forms.rs");
        assert!(on_disk(&ide, "/w/src/main.rs").starts_with("mod forms;\n"));
        assert!(ide.services.fs.is_file("/w/src/forms/round.rs") && !ide.services.fs.exists("/w/src/shapes"));
        assert!(ide.workspace.as_ref().unwrap().index.contains("/w/src/forms/round.rs"));
    }

    #[test]
    fn the_edits_of_the_server_come_before_the_rename() {
        let mut ide = ide();
        let asked = Asked { from: "/w/src/shapes.rs".into(), to: "/w/src/forms.rs".into(), request: 4, until_ms: u64::MAX };
        ide.editors.moves.asked = Some(asked.clone());
        assert!(ide.move_path("/w/c/stats.h", "/w/c/x.h").is_err(), "one after the other");
        let at = |line, start, end| LspRange { start: LspPosition { line, character: start }, end: LspPosition { line, character: end } };
        let edit = |range| TextEdit { range, text: "forms".into() };
        let files = [FileEdits::new("/w/src/main.rs", vec![edit(at(1, 12, 18)), edit(at(0, 4, 10))])];
        let pending = |id| Pending { id, request: Request::RenameFiles, path: String::new(), version: 0 };
        assert!(ide.rename_answered(&pending(3), &files) && ide.services.fs.is_file("/w/src/shapes.rs"), "an answer that is too late");
        assert!(ide.rename_answered(&pending(4), &files));
        assert_eq!(on_disk(&ide, "/w/src/main.rs"), "mod forms;\nfn main() { forms::area(); }\n");
        assert!(ide.services.fs.is_file("/w/src/forms/round.rs") && ide.editors.moves.asked.is_none());
        ide.editors.moves.asked = Some(Asked { from: "/w/src/forms.rs".into(), to: "/w/src/late.rs".into(), until_ms: 0, ..asked });
        ide.file_moves_tick();
        assert!(on_disk(&ide, "/w/src/main.rs").starts_with("mod late;\n"), "without an answer the line is changed here");
    }
}
