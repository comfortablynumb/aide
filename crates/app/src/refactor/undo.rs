//! Taking a change of several files back in all of them, and making it
//! again.

use super::rewrite::{fingerprint, Report, Step};
use super::{not_written, Doing, Failed, Order};
use crate::ide::Ide;
use crate::tabs::DocId;
use crate::util::count_of;
use aide_editor::{apply_action, EditorAction};
use aide_lsp::Fate;

/// A change of several files that was made.
#[derive(Debug)]
pub(crate) struct Made {
    pub title: String,
    pub steps: Vec<Step>,
    /// It was taken back, and can be made again.
    pub undone: bool,
}

/// A change that is being taken back, or made again.
pub(super) struct Turn {
    made: Made,
    /// Documents without other unsaved changes: they are saved.
    saves: Vec<DocId>,
    /// Files that were changed since, which stay as they are.
    left: Vec<Failed>,
}

/// Where a file of the change is now.
enum Found {
    /// In a tab, where it was turned; `clean` when nothing else there is
    /// unsaved.
    InTab {
        doc: DocId,
        clean: bool,
    },
    OnDisk,
    ChangedSince,
}

impl Ide {
    /// Remembers a change that was made in several files.
    pub(crate) fn remember_change(&mut self, title: String, steps: Vec<Step>) {
        self.lsp.refactor.made = Some(Made { title, steps, undone: false });
    }

    /// Undo and Redo, as keys and menus ask for them: a change of several
    /// files is taken back, or made again, in all of them.
    pub(crate) fn step_history(&mut self, redo: bool) {
        match self.is_at_change(redo) {
            true => {
                let done = self.turn_change();
                self.status_of(done);
            }
            false => drop(self.edit(if redo { EditorAction::Redo } else { EditorAction::Undo })),
        }
    }

    /// Whether the next step of the active tab is the last change of
    /// several files. A file that was opened after it has no step of its
    /// own, but belongs to it as well.
    pub(super) fn is_at_change(&self, redo: bool) -> bool {
        let Some(made) = self.lsp.refactor.made.as_ref().filter(|made| made.undone == redo) else {
            return false;
        };
        let Some((tab, document)) = self.editors.active.and_then(|index| Some((self.editors.tabs.get(index)?, self.editors.document(index)?))) else {
            return false;
        };
        let (undo, again) = (document.buffer().undo_step(), document.buffer().redo_step());
        let next = if redo { again } else { undo };
        let blank = undo.is_none() && (!redo || again.is_none());
        made.steps.iter().any(|step| {
            let is_step = next.is_some_and(|id| step.tab == Some((tab.doc, id)));
            is_step || (blank && document.path.as_deref() == Some(step.path()))
        })
    }

    /// Takes the last change of several files back; when that was done,
    /// makes it again.
    pub fn turn_change(&mut self) -> Result<(), String> {
        self.refuse_while_busy()?;
        let mut made = self.lsp.refactor.made.take().ok_or("there is no change of several files to take back")?;
        let forth = made.undone;
        let mut turn = Turn { made: Made { title: std::mem::take(&mut made.title), steps: Vec::new(), undone: !forth }, saves: Vec::new(), left: Vec::new() };
        let mut orders = Vec::new();

        for mut step in made.steps {
            match self.turn_tab(&mut step, forth) {
                Found::InTab { doc, clean } => turn.saves.extend(clean.then_some(doc)),
                Found::OnDisk => {
                    let (file, expects) = step.way(forth);
                    orders.push(Order { file: file.clone(), expects: Some(expects) });
                }
                Found::ChangedSince => {
                    turn.left.push(Failed { path: step.path().to_string(), why: "it was changed since".to_string() });
                    continue;
                }
            }

            turn.made.steps.push(step);
        }

        self.lsp.refactor.doing = Some(Doing::Turning(turn));
        self.write_files(orders, false);
        Ok(())
    }

    /// Takes one file back in its tab, or makes the change there again.
    fn turn_tab(&mut self, step: &mut Step, forth: bool) -> Found {
        let Some((index, document)) = self.editors.find_path(step.path()).and_then(|index| Some((index, self.editors.document(index)?))) else {
            return Found::OnDisk;
        };
        let (file, expects) = step.way(forth);
        let (buffer, doc) = (document.buffer(), self.editors.tabs[index].doc);
        let (undo, redo, clean) = (buffer.undo_step(), buffer.redo_step(), !buffer.is_dirty());
        let goes = file.fate == Fate::Goes;

        if fingerprint(document.rope()) != expects || (goes && !clean) {
            return Found::ChangedSince;
        }

        if goes {
            self.close_tab(index);
            return Found::OnDisk;
        }

        let (next, action) = if forth { (redo, EditorAction::Redo) } else { (undo, EditorAction::Undo) };

        if next.is_some_and(|id| step.tab == Some((doc, id))) {
            self.editors.edit_with(index, |document, view| apply_action(document, view, action));
            return Found::InTab { doc, clean };
        }

        if self.edit_tab(index, &file.clone()).is_err() {
            return Found::ChangedSince;
        }

        step.tab = None;

        // A file opened since gets no step that would change it alone.
        if let Some((document, _)) = self.editors.pair_mut(index).filter(|_| undo.is_none()) {
            document.forget_history();
        }

        Found::InTab { doc, clean }
    }

    pub(super) fn finish_turn(&mut self, mut turn: Turn, report: Report) {
        self.save_documents(&turn.saves);
        let failed: Vec<Failed> = turn.left.into_iter().chain(report.failed).collect();
        turn.made.steps.retain(|step| !failed.iter().any(|failed| failed.path == step.path()));
        let undone = turn.made.undone;
        let files: Vec<_> = turn.made.steps.iter().map(|step| step.way(!undone).0.clone()).collect();
        self.follow_steps(files.iter());
        self.lsp.refactor.outcome = self.outcome_of(turn.made.title.clone(), &turn.made.steps, failed.clone());
        let (what, again) = if undone { ("Took back", "Redo makes it again") } else { ("Made again", "Undo takes it back") };
        let files = count_of(turn.made.steps.len(), "file", "s");
        self.set_status(format!("{what} in {files}: {}. {again}{}", turn.made.title, not_written(&failed)));
        self.lsp.refactor.made = Some(turn.made);
    }
}
