//! Changing files that no tab shows, on a worker thread, and how each
//! change is taken back.

use super::preview::{places_of, Previewed};
use crate::local_history::Keeper;
use crate::tabs::DocId;
use crate::util::hash_of;
use aide_lsp::{Fate, FileEdits, LspPosition, LspRange, TextEdit};
use aide_text::{Edit, LineEnding, Rope, StepId, Transaction};
use aide_workspace::{decode, parent_of, Encoding, FileSystem};
use serde::Serialize;

/// A change of one file: how it is made, and how it is taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub there: FileEdits,
    pub back: FileEdits,
    /// Fingerprints of the text before and after.
    pub before: u64,
    pub after: u64,
    /// Where a tab showed the file: its document, and the step of the
    /// history the change is there.
    pub tab: Option<(DocId, StepId)>,
}

/// The same for texts that only end their lines in another way.
pub(crate) fn fingerprint(text: &Rope) -> u64 {
    hash_of(text.chunks().flat_map(str::bytes).filter(|byte| *byte != b'\r'))
}

/// What a server wants changed, in characters of `text`; new lines end
/// as `ending` says.
pub(crate) fn edits_in(text: &Rope, file: &FileEdits, ending: LineEnding) -> Vec<Edit> {
    let inserted = |text: &str| LineEnding::normalize(text).replace('\n', ending.as_str());
    file.edits.iter().map(|edit| Edit::new(edit.range.start.to_offset(text), edit.range.end.to_offset(text), inserted(&edit.text))).collect()
}

/// Edits in characters of `text`, the way a server describes them.
pub(crate) fn described(text: &Rope, edits: &[Edit]) -> Vec<TextEdit> {
    let place = |offset| LspPosition::from_offset(text, offset);
    let describe =
        |edit: &Edit| TextEdit { range: LspRange { start: place(edit.start), end: place(edit.end) }, text: LineEnding::normalize(&edit.text).into_owned() };
    edits.iter().map(describe).collect()
}

impl Step {
    /// Changes `text` and says how that is taken back.
    pub(crate) fn of(text: &mut Rope, there: FileEdits, ending: LineEnding) -> Result<Self, String> {
        let before = fingerprint(text);
        let edits = Transaction::new(edits_in(text, &there, ending)).map_err(|error| error.to_string())?;
        let inverse = edits.apply(text).map_err(|error| error.to_string())?.inverse;
        let fate = match there.fate {
            Fate::IsNew => Fate::Goes,
            Fate::Goes => Fate::IsNew,
            _ => Fate::Stays,
        };
        let back = FileEdits { fate, ..FileEdits::new(there.path.clone(), described(text, inverse.edits())) };
        Ok(Self { back, before, after: fingerprint(text), there, tab: None })
    }

    pub(crate) fn path(&self) -> &str {
        &self.there.path
    }

    /// The edits for one of the two directions, and the fingerprint of
    /// the text they are meant for.
    pub(crate) fn way(&self, forth: bool) -> (&FileEdits, u64) {
        match forth {
            true => (&self.there, self.before),
            false => (&self.back, self.after),
        }
    }
}

/// A file on disk that is to be changed.
#[derive(Debug, Clone)]
pub(crate) struct Order {
    pub file: FileEdits,
    /// Fingerprint of the text the edits are meant for, when it is known.
    pub expects: Option<u64>,
}

impl Order {
    pub(crate) fn new(file: FileEdits) -> Self {
        Self { file, expects: None }
    }

    pub(crate) fn fits(&self, text: &Rope) -> bool {
        self.expects.is_none_or(|expected| expected == fingerprint(text))
    }
}

/// A file that was left as it is, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failed {
    pub path: String,
    pub why: String,
}

/// What became of the files of a [`Job`].
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub steps: Vec<Step>,
    pub failed: Vec<Failed>,
}

/// Files that are changed together.
pub(crate) struct Job {
    pub orders: Vec<Order>,
    /// Nothing is written when one of them cannot be changed.
    pub all_or_none: bool,
    /// Keeps the text they had.
    pub keeper: Option<Keeper>,
}

/// A file on disk, read to be changed.
pub(crate) struct Source {
    pub text: Rope,
    ending: LineEnding,
    encoding: Encoding,
    old: Vec<u8>,
}

/// A file as it will be written.
pub(crate) struct Ready {
    step: Step,
    source: Source,
}

impl Source {
    fn of(old: Vec<u8>) -> Self {
        let (text, encoding) = decode(old.clone());
        Self { ending: LineEnding::detect(&text), text: Rope::from_str(&text), encoding, old }
    }

    pub(crate) fn read(fs: &dyn FileSystem, path: &str) -> Result<Self, String> {
        fs.read(path).map(Self::of).map_err(|error| error.to_string())
    }

    /// Changes the text; nothing is written yet.
    pub(crate) fn change(mut self, file: FileEdits) -> Result<Ready, String> {
        Ok(Ready { step: Step::of(&mut self.text, file, self.ending)?, source: self })
    }
}

impl Ready {
    /// Writes the file with the line ends and the encoding it had.
    pub(crate) fn write(self, fs: &dyn FileSystem, keeper: Option<&Keeper>) -> Result<Step, String> {
        let (path, source) = (self.step.path(), &self.source);

        if let Some(keeper) = keeper {
            keeper.keep(path, &source.old);
        }

        let folder = parent_of(path).filter(|_| self.step.there.fate == Fate::IsNew);
        let made = folder.map_or(Ok(()), |folder| fs.create_dir_all(folder));
        let write = || fs.write(path, &source.encoding.encode_or_utf8(&source.text.to_string()).0);
        let done = made.and_then(|()| if self.step.there.fate == Fate::Goes { fs.remove(path) } else { write() });
        done.map(|()| self.step).map_err(|error| error.to_string())
    }
}

fn prepare(fs: &dyn FileSystem, order: &Order) -> Result<Ready, String> {
    let path = order.file.path.as_str();
    let is_new = order.file.fate == Fate::IsNew;

    if is_new && fs.exists(path) {
        return Err("there is a file of that name already".to_string());
    }

    let source = if is_new { Source::of(Vec::new()) } else { Source::read(fs, path)? };

    if !order.fits(&source.text) {
        return Err("it was changed since".to_string());
    }

    source.change(order.file.clone())
}

impl Job {
    /// Changes the files. Each is read, changed and let go again, so that
    /// the memory needed does not grow with their number.
    pub(crate) fn run(&self, fs: &dyn FileSystem) -> Report {
        let failure = |order: &Order, why| Failed { path: order.file.path.clone(), why };

        if self.all_or_none {
            let failed: Vec<Failed> = self.orders.iter().filter_map(|order| Some(failure(order, prepare(fs, order).err()?))).collect();

            if !failed.is_empty() {
                return Report { steps: Vec::new(), failed };
            }
        }

        let mut report = Report::default();

        for order in &self.orders {
            match prepare(fs, order).and_then(|ready| ready.write(fs, self.keeper.as_ref())) {
                Ok(step) => report.steps.push(step),
                Err(why) => report.failed.push(failure(order, why)),
            }
        }

        report
    }
}

/// Reads what the edits would change; `open` is the text of a file that
/// a tab shows.
pub(crate) fn look(fs: &dyn FileSystem, (file, open): (FileEdits, Option<Rope>)) -> Result<Previewed, Failed> {
    let failure = |why: String| Failed { path: file.path.clone(), why };
    let read = || fs.read(&file.path).map(|bytes| Rope::from_str(&decode(bytes).0)).map_err(|error| failure(error.to_string()));
    let text = open.map_or_else(read, Ok)?;
    let edits = Transaction::new(edits_in(&text, &file, LineEnding::Lf)).map_err(|error| failure(error.to_string()))?;
    let (expects, places) = (fingerprint(&text), places_of(&text, edits.edits()));
    Ok(Previewed { file, expects, included: true, places })
}
