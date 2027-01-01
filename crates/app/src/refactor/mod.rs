//! Changes of several files at once: a rename, or a fix of the language
//! server. Files open in a tab are changed there, the others on disk by
//! a worker thread. One Undo takes all of it back.

mod preview;
mod rewrite;
#[cfg(test)]
mod tests;
mod undo;

use crate::ide::Ide;
use crate::local_history::Reason;
use crate::tabs::DocId;
use crate::util::count_of;
use aide_editor::{apply_action, EditorAction};
use aide_lsp::{Fate, FileEdits, LspEvent, Pending, Request};
use aide_text::{movement, LineEnding, Rope};
use aide_workspace::file_name_of;
pub(crate) use preview::{Piece, PlaceShown, Preview, PreviewRow, Previewed};
pub(crate) use rewrite::{described, edits_in, Failed, Job, Order, Source, Step};
use serde::Serialize;
use std::sync::mpsc::{channel, Receiver, Sender};
use undo::{Made, Turn};

/// A rename the language server was asked for.
struct Asked {
    request: u64,
    title: String,
    /// List what it changes before it is made.
    looks_first: bool,
}

/// A change that is under way: what was done in the tabs.
struct Making {
    title: String,
    tabs: Vec<Step>,
    /// Documents without other unsaved changes: they are saved.
    saves: Vec<DocId>,
    /// Files that get another path afterwards.
    moves: Vec<MovedFile>,
}

/// What will be done in a tab.
pub(crate) struct Planned {
    index: usize,
    pub step: Step,
}

/// What the worker is busy with.
enum Doing {
    Looking(String),
    Making(Making),
    Turning(Turn),
}

/// What the worker tells.
enum News {
    Seen(Vec<Result<Previewed, Failed>>),
    Done(rewrite::Report),
}

/// A file that was changed, for tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangedFile {
    pub path: String,
    pub edits: usize,
    pub saved: bool,
}

/// A file that got another path, for tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MovedFile {
    pub from: String,
    pub to: String,
}

/// What became of the last change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub title: String,
    pub files: Vec<ChangedFile>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<MovedFile>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<Failed>,
}

pub(crate) struct Refactor {
    /// What a rename would change, while it is listed.
    pub(crate) preview: Option<Preview>,
    /// The last change, which one Undo takes back.
    made: Option<Made>,
    asked: Option<Asked>,
    /// What a server answered a tool, until the tool takes it.
    pub(crate) answer: Option<LspEvent>,
    doing: Option<Doing>,
    pub(crate) outcome: Outcome,
    inbox: Receiver<News>,
    outbox: Sender<News>,
}

impl Default for Refactor {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { preview: None, made: None, asked: None, answer: None, doing: None, outcome: Outcome::default(), inbox, outbox }
    }
}

impl Refactor {
    /// Whether files are being read or written.
    pub(crate) fn is_busy(&self) -> bool {
        self.doing.is_some()
    }
}

/// The files that get another path, and what is done to the others.
fn split_moves(orders: Vec<Order>) -> (Vec<MovedFile>, Vec<Order>) {
    let mut moves = Vec::new();
    let mut rest = Vec::new();

    for mut order in orders {
        match std::mem::take(&mut order.file.fate) {
            Fate::MovesTo(to) => moves.push(MovedFile { from: order.file.path.clone(), to }),
            fate => order.file.fate = fate,
        }

        if !order.file.is_empty() {
            rest.push(order);
        }
    }

    (moves, rest)
}

impl Ide {
    /// Remembers what the request for a rename was about.
    pub(crate) fn rename_asked(&mut self, request: u64, title: String, looks_first: bool) {
        self.lsp.refactor.asked = Some(Asked { request, title, looks_first });
    }

    /// `Rename old to new`, for the name at a place of the document.
    pub(crate) fn rename_title(&self, index: usize, offset: usize, new: &str) -> String {
        let old = self.editors.document(index).map(|document| document.rope().slice(movement::word_range_at(document.rope(), offset)).to_string());
        format!("Rename {} to {new}", old.unwrap_or_default())
    }

    /// The server answered a rename, or a request to reformat.
    pub(crate) fn server_edits_came(&mut self, pending: &Pending, files: Vec<FileEdits>) -> Result<(), String> {
        if pending.request != Request::Rename {
            self.refuse_stale(pending)?;
            return self.change_files("Reformatted", files.into_iter().map(Order::new).collect());
        }

        let asked = self.lsp.refactor.asked.take_if(|asked| asked.request == pending.id);
        self.rename_came(pending, files, asked.map_or_else(|| ("Rename".to_string(), false), |asked| (asked.title, asked.looks_first)))
    }

    fn refuse_stale(&mut self, pending: &Pending) -> Result<(), String> {
        self.lsp_sync();
        self.lsp.is_current(pending).then_some(()).ok_or_else(|| "The text changed meanwhile: try again".to_string())
    }

    /// Renames with the edits of the server, or lists them first.
    pub(crate) fn rename_came(&mut self, pending: &Pending, mut files: Vec<FileEdits>, (title, looks_first): (String, bool)) -> Result<(), String> {
        self.refuse_stale(pending)?;
        files.sort_by(|first, second| first.path.cmp(&second.path));

        if files.iter().all(FileEdits::is_empty) {
            return Err("Nothing here can be renamed".to_string());
        }

        match looks_first {
            true => self.look_at(title, files),
            false => self.change_files(&title, files.into_iter().map(Order::new).collect()),
        }
    }

    /// Reads what the edits would change, to list it.
    pub(crate) fn look_at(&mut self, title: String, files: Vec<FileEdits>) -> Result<(), String> {
        self.refuse_while_busy()?;

        if files.iter().any(|file| matches!(file.fate, Fate::MovesTo(_))) {
            return Err("This is renamed together with its file, which cannot be listed first: Enter in the prompt renames it".to_string());
        }

        let open = |file: FileEdits| {
            let text: Option<Rope> = self.rope_of(&file.path).cloned();
            (file, text)
        };
        let files: Vec<(FileEdits, Option<Rope>)> = files.into_iter().filter(|file| !file.is_empty()).map(open).collect();
        self.lsp.refactor.doing = Some(Doing::Looking(title));
        let fs = self.services.fs.clone();
        self.work(move || News::Seen(files.into_iter().map(|file| rewrite::look(fs.as_ref(), file)).collect()));
        Ok(())
    }

    fn refuse_while_busy(&self) -> Result<(), String> {
        if self.lsp.refactor.is_busy() {
            return Err("The change before is still being written".to_string());
        }

        Ok(())
    }

    fn work(&self, job: impl FnOnce() -> News + Send + 'static) {
        let (outbox, waker) = (self.lsp.refactor.outbox.clone(), self.waker.clone());
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(job());
            waker();
        }));
    }

    /// Changes files: all of them, or none when one cannot be changed.
    /// Those with a tab are changed there, the others on disk.
    pub(crate) fn change_files(&mut self, title: &str, orders: Vec<Order>) -> Result<(), String> {
        self.refuse_while_busy()?;
        let (moves, orders) = split_moves(orders);

        if moves.is_empty() && orders.is_empty() {
            self.lsp.refactor.outcome = Outcome { title: title.to_string(), ..Outcome::default() };
            self.set_status(format!("{title}: there is nothing to change"));
            return Ok(());
        }

        let (open, closed): (Vec<Order>, Vec<Order>) = orders.into_iter().partition(|order| self.editors.find_path(&order.file.path).is_some());

        if let ([order], true) = (open.as_slice(), closed.is_empty() && moves.is_empty()) {
            return self.change_one(title, order);
        }

        let planned: Vec<Planned> = open.into_iter().map(|order| self.plan_tab(order)).collect::<Result<_, String>>()?;
        let clean = |planned: &&Planned| self.editors.document(planned.index).is_some_and(|document| !document.buffer().is_dirty());
        let saves = planned.iter().filter(clean).filter_map(|planned| Some(self.editors.tabs.get(planned.index)?.doc)).collect();
        let tabs: Vec<Step> = planned.into_iter().map(|planned| self.change_tab(planned)).collect::<Result<_, String>>()?;
        self.lsp.refactor.doing = Some(Doing::Making(Making { title: title.to_string(), tabs, saves, moves }));
        self.write_files(closed, true);
        Ok(())
    }

    /// A change of nothing but one open file is an edit like any other.
    fn change_one(&mut self, title: &str, order: &Order) -> Result<(), String> {
        let step = self.plan_tab(order.clone()).and_then(|planned| self.change_tab(planned))?;
        let edits = step.there.edits.len();
        self.lsp.refactor.outcome = self.outcome_of(title.to_string(), &[step], Vec::new());
        self.set_status(format!("{title}: {}", count_of(edits, "edit", "s")));
        Ok(())
    }

    /// The tab of a file and the change in it, before anything is done.
    pub(crate) fn plan_tab(&self, order: Order) -> Result<Planned, String> {
        let index = self.editors.find_path(&order.file.path).ok_or("the tab is gone")?;
        let mut text = self.editors.document(index).ok_or("the tab is gone")?.rope().clone();

        if !order.fits(&text) {
            return Err(format!("{} was changed since; nothing was changed now", file_name_of(&order.file.path)));
        }

        Ok(Planned { index, step: Step::of(&mut text, order.file, LineEnding::Lf)? })
    }

    fn edit_tab(&mut self, index: usize, file: &FileEdits) -> Result<(), String> {
        let edits = self.editors.document(index).map(|document| edits_in(document.rope(), file, LineEnding::Lf)).unwrap_or_default();
        self.apply_edits_to_tab(index, edits).map(|_| ()).map_err(|error| error.to_string())
    }

    /// Makes a planned change, and remembers where it is in the history.
    pub(crate) fn change_tab(&mut self, Planned { index, mut step }: Planned) -> Result<Step, String> {
        let doc = self.editors.tabs.get(index).ok_or("the tab is gone")?.doc;
        self.edit_tab(index, &step.there)?;
        step.tab = self.editors.document(index).and_then(|document| Some((doc, document.buffer().undo_step()?)));
        Ok(step)
    }

    /// Has the worker change files on disk.
    fn write_files(&mut self, orders: Vec<Order>, all_or_none: bool) {
        orders.iter().for_each(|order| self.note_user_edit(&order.file.path));
        let job = Job { orders, all_or_none, keeper: self.keeper(Reason::Refactored) };
        let fs = self.services.fs.clone();
        self.work(move || News::Done(job.run(fs.as_ref())));
    }

    /// Takes in what the worker did.
    pub(crate) fn drain_refactor(&mut self) {
        while let Ok(news) = self.lsp.refactor.inbox.try_recv() {
            match (self.lsp.refactor.doing.take(), news) {
                (Some(Doing::Looking(title)), News::Seen(found)) => self.show_preview(title, found),
                (Some(Doing::Making(making)), News::Done(report)) => self.finish_change(making, report),
                (Some(Doing::Turning(turn)), News::Done(report)) => self.finish_turn(turn, report),
                _ => {}
            }

            self.request_redraw();
        }
    }

    fn finish_change(&mut self, making: Making, report: rewrite::Report) {
        if let Some(failed) = report.failed.first().filter(|_| report.steps.is_empty()) {
            let why = format!("Nothing was changed: {}: {}", failed.path, failed.why);
            self.undo_in_tabs(&making.tabs);
            self.lsp.refactor.outcome = Outcome { title: making.title, failed: report.failed, ..Outcome::default() };
            return self.set_status(why);
        }

        self.save_documents(&making.saves);
        let steps: Vec<Step> = making.tabs.into_iter().chain(report.steps).collect();
        self.follow_steps(steps.iter().map(|step| &step.there));
        let outcome = self.outcome_of(making.title, &steps, report.failed);
        self.lsp.refactor.made = making.moves.is_empty().then(|| Made { title: outcome.title.clone(), steps, undone: false });
        self.report_change(&outcome);
        self.lsp.refactor.outcome = outcome;

        for moved in making.moves {
            match self.move_path_and_save(&moved.from, &moved.to) {
                Ok(()) => self.lsp.refactor.outcome.moved.push(moved),
                Err(why) => self.set_status(why),
            }
        }
    }

    fn report_change(&mut self, outcome: &Outcome) {
        let places: usize = outcome.files.iter().map(|file| file.edits).sum();
        let (places, files) = (count_of(places, "place", "s"), count_of(outcome.files.len(), "file", "s"));
        let undo = if self.is_at_change(false) { ". Undo takes all of it back" } else { "" };
        self.set_status(format!("{}: {places} in {files}{undo}{}", outcome.title, not_written(&outcome.failed)));
    }

    fn outcome_of(&self, title: String, steps: &[Step], failed: Vec<Failed>) -> Outcome {
        let saved =
            |path: &str| self.editors.find_path(path).and_then(|index| self.editors.document(index)).is_none_or(|document| !document.buffer().is_dirty());
        let file = |step: &Step| ChangedFile { path: step.path().to_string(), edits: step.there.edits.len(), saved: saved(step.path()) };
        Outcome { title, files: steps.iter().map(file).collect(), moved: Vec::new(), failed }
    }

    /// Takes back what was done in tabs, when the rest could not be.
    fn undo_in_tabs(&mut self, steps: &[Step]) {
        for (doc, id) in steps.iter().filter_map(|step| step.tab) {
            let index = self.editors.tabs.iter().position(|tab| tab.doc == doc);

            if let Some(index) = index.filter(|index| self.editors.document(*index).is_some_and(|document| document.buffer().undo_step() == Some(id))) {
                self.editors.edit_with(index, |document, view| apply_action(document, view, EditorAction::Undo));
            }
        }
    }

    /// Saves documents as they are, without the clean-up.
    pub(crate) fn save_documents(&mut self, docs: &[DocId]) {
        for doc in docs {
            if let Some(index) = self.editors.tabs.iter().position(|tab| tab.doc == *doc) {
                if let Err(error) = self.store_tab(index) {
                    self.set_status(error.to_string());
                }
            }
        }
    }

    /// The tree, the language servers and Git learn about the files.
    fn follow_steps<'a>(&mut self, files: impl Iterator<Item = &'a FileEdits>) {
        for file in files {
            match file.fate {
                Fate::IsNew => self.add_to_index(&file.path),
                Fate::Goes => self.drop_from_index(&file.path),
                _ => {}
            }
        }

        self.os.tree_watch.look_soon();
        self.lsp_sync();
        self.vcs_refresh();
    }
}

/// What is said about files that could not be written.
fn not_written(failed: &[Failed]) -> String {
    let first = failed.first().map(|first| format!("; {} left as before ({}: {})", count_of(failed.len(), "file", "s"), file_name_of(&first.path), first.why));
    first.unwrap_or_default()
}
