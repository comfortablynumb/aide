//! A merge of two versions of a text that started from the same one, as
//! rows of three columns: the current version, the result, the incoming.

use crate::change::{changes, Change};
use std::ops::Range;

/// A text that is looked up line by line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lines {
    text: String,
    /// Where each line starts.
    starts: Vec<usize>,
}

impl Lines {
    pub fn new(text: String) -> Self {
        let text = if text.contains('\r') { text.replace("\r\n", "\n") } else { text };
        let mut starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        starts.pop_if(|start| *start == text.len());
        Self { text, starts }
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// A line without its end.
    pub fn line(&self, index: usize) -> &str {
        let Some(start) = self.starts.get(index) else {
            return "";
        };
        let end = self.starts.get(index + 1).copied().unwrap_or(self.text.len());
        self.text[*start..end].trim_end_matches('\n')
    }
}

/// Who changed a passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkKind {
    Same,
    Current,
    Incoming,
    /// Both, in the same way.
    Both,
    /// Both, each in another way.
    Conflict,
}

/// A passage, as lines of the text both started from and of the two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub kind: ChunkKind,
    pub base: Range<usize>,
    pub current: Range<usize>,
    pub incoming: Range<usize>,
    pub taken: Taken,
}

/// What of a passage goes into the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// Not decided yet.
    Open,
    /// Neither version: the text both started from.
    Base,
    Current,
    Incoming,
    /// Both versions, in this order.
    CurrentIncoming,
    IncomingCurrent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeSide {
    Current,
    Incoming,
}

impl Taken {
    pub fn has(self, side: MergeSide) -> bool {
        let both = matches!(self, Taken::CurrentIncoming | Taken::IncomingCurrent);
        both || self == if side == MergeSide::Current { Taken::Current } else { Taken::Incoming }
    }

    /// Adds a side behind what is taken, or takes it out again; `none` is
    /// what is left when there is nothing.
    fn toggled(self, side: MergeSide, none: Taken) -> Taken {
        let (own, other) = match side {
            MergeSide::Current => (Taken::Current, Taken::Incoming),
            MergeSide::Incoming => (Taken::Incoming, Taken::Current),
        };

        match (self.has(side), self.has(if side == MergeSide::Current { MergeSide::Incoming } else { MergeSide::Current })) {
            (true, true) => other,
            (true, false) => none,
            (false, true) => {
                if side == MergeSide::Current {
                    Taken::IncomingCurrent
                } else {
                    Taken::CurrentIncoming
                }
            }
            (false, false) => own,
        }
    }
}

/// Which of the three texts a line of the result is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Base,
    Current,
    Incoming,
}

/// A row of the view: a line of each column, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergeRow {
    pub chunk: usize,
    pub current: Option<usize>,
    pub result: Option<(Source, usize)>,
    pub incoming: Option<usize>,
}

/// The merge of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Merge3 {
    pub base: Lines,
    pub current: Lines,
    pub incoming: Lines,
    pub chunks: Vec<Chunk>,
}

/// How far a side is ahead of the base, and its changes still to come.
struct SideChanges {
    changes: std::iter::Peekable<std::vec::IntoIter<Change>>,
    shift: isize,
}

impl SideChanges {
    fn new(base: &Lines, side: &Lines) -> Self {
        Self { changes: changes(&base.text, &side.text).into_iter().peekable(), shift: 0 }
    }

    fn next_start(&mut self) -> Option<usize> {
        self.changes.peek().map(|change| change.old.start)
    }

    /// Takes the changes that reach into `region`, which grows with them.
    fn absorb(&mut self, region: &mut Range<usize>) -> bool {
        let mut any = false;

        while let Some(change) = self.changes.next_if(|change| change.old.start <= region.end) {
            region.end = region.end.max(change.old.end);
            self.shift += change.new.len() as isize - change.old.len() as isize;
            any = true;
        }

        any
    }

    fn at(&self, line: usize) -> usize {
        line.saturating_add_signed(self.shift)
    }
}

impl Merge3 {
    /// Finds the passages; what only one side changed is taken at once.
    pub fn new(base: &str, current: &str, incoming: &str) -> Self {
        let [base, current, incoming] = [base, current, incoming].map(|text| Lines::new(text.to_string()));
        let (mut ours, mut theirs) = (SideChanges::new(&base, &current), SideChanges::new(&base, &incoming));
        let mut chunks = Vec::new();
        let mut done = 0;

        while let Some(start) = [ours.next_start(), theirs.next_start()].into_iter().flatten().min() {
            push_same(&mut chunks, (&ours, &theirs), done..start);
            let (from_current, from_incoming) = (ours.at(start), theirs.at(start));
            let mut region = start..start;
            let (mut by_current, mut by_incoming) = (false, false);

            loop {
                let more = (ours.absorb(&mut region), theirs.absorb(&mut region));
                (by_current, by_incoming) = (by_current || more.0, by_incoming || more.1);

                if more == (false, false) {
                    break;
                }
            }

            done = region.end;
            let ranges = (from_current..ours.at(done), from_incoming..theirs.at(done));
            let same = ranges.0.len() == ranges.1.len() && ranges.0.clone().zip(ranges.1.clone()).all(|(a, b)| current.line(a) == incoming.line(b));
            let (kind, taken) = match (by_current, by_incoming) {
                (true, true) if same => (ChunkKind::Both, Taken::Current),
                (true, true) => (ChunkKind::Conflict, Taken::Open),
                (true, false) => (ChunkKind::Current, Taken::Current),
                _ => (ChunkKind::Incoming, Taken::Incoming),
            };
            chunks.push(Chunk { kind, base: region, current: ranges.0, incoming: ranges.1, taken });
        }

        push_same(&mut chunks, (&ours, &theirs), done..base.len());
        Self { base, current, incoming, chunks }
    }

    /// Conflicts that are not decided yet.
    pub fn open(&self) -> usize {
        self.chunks.iter().filter(|chunk| chunk.taken == Taken::Open).count()
    }

    pub fn toggle(&mut self, chunk: usize, side: MergeSide) {
        if let Some(chunk) = self.chunks.get_mut(chunk).filter(|chunk| !matches!(chunk.kind, ChunkKind::Same | ChunkKind::Both)) {
            let none = if chunk.kind == ChunkKind::Conflict { Taken::Open } else { Taken::Base };
            chunk.taken = chunk.taken.toggled(side, none);
        }
    }

    pub fn take(&mut self, chunk: usize, taken: Taken) {
        if let Some(chunk) = self.chunks.get_mut(chunk).filter(|chunk| chunk.kind != ChunkKind::Same) {
            chunk.taken = taken;
        }
    }

    /// Decides every conflict that is left the same way.
    pub fn take_open(&mut self, taken: Taken) {
        self.chunks.iter_mut().filter(|chunk| chunk.taken == Taken::Open).for_each(|chunk| chunk.taken = taken);
    }

    /// The lines of the result in a passage. One that is not decided
    /// shows what both sides started from.
    fn result_of(chunk: &Chunk) -> Vec<(Source, usize)> {
        let base = || chunk.base.clone().map(|line| (Source::Base, line));
        let current = || chunk.current.clone().map(|line| (Source::Current, line));
        let incoming = || chunk.incoming.clone().map(|line| (Source::Incoming, line));

        match chunk.taken {
            Taken::Open | Taken::Base => base().collect(),
            Taken::Current => current().collect(),
            Taken::Incoming => incoming().collect(),
            Taken::CurrentIncoming => current().chain(incoming()).collect(),
            Taken::IncomingCurrent => incoming().chain(current()).collect(),
        }
    }

    /// The three columns, with every passage as tall as its longest one.
    pub fn rows(&self) -> Vec<MergeRow> {
        let mut rows = Vec::new();

        for (index, chunk) in self.chunks.iter().enumerate() {
            let result = Self::result_of(chunk);
            let line = |range: &Range<usize>, at: usize| (at < range.len()).then_some(range.start + at);
            let row =
                |at: usize| MergeRow { chunk: index, current: line(&chunk.current, at), result: result.get(at).copied(), incoming: line(&chunk.incoming, at) };
            rows.extend((0..result.len().max(chunk.current.len()).max(chunk.incoming.len())).map(row));
        }

        rows
    }

    pub fn line_of(&self, (source, line): (Source, usize)) -> &str {
        match source {
            Source::Base => self.base.line(line),
            Source::Current => self.current.line(line),
            Source::Incoming => self.incoming.line(line),
        }
    }

    /// The merged text. Conflicts that are left get the marks git writes,
    /// with the names of the two sides.
    pub fn text(&self, (current, incoming): (&str, &str)) -> String {
        let mut lines: Vec<&str> = Vec::new();
        let (start, end) = (format!("<<<<<<< {current}"), format!(">>>>>>> {incoming}"));

        for chunk in &self.chunks {
            if chunk.taken != Taken::Open {
                lines.extend(Self::result_of(chunk).into_iter().map(|line| self.line_of(line)));
                continue;
            }

            lines.push(&start);
            lines.extend(chunk.current.clone().map(|line| self.current.line(line)));
            lines.push("=======");
            lines.extend(chunk.incoming.clone().map(|line| self.incoming.line(line)));
            lines.push(&end);
        }

        let mut text = lines.join("\n");

        if !lines.is_empty() && [&self.current, &self.incoming].iter().any(|side| side.text.ends_with('\n')) {
            text.push('\n');
        }

        text
    }
}

fn push_same(chunks: &mut Vec<Chunk>, (ours, theirs): (&SideChanges, &SideChanges), base: Range<usize>) {
    if !base.is_empty() {
        let (current, incoming) = (ours.at(base.start)..ours.at(base.end), theirs.at(base.start)..theirs.at(base.end));
        chunks.push(Chunk { kind: ChunkKind::Same, base, current, incoming, taken: Taken::Current });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "a\nb\nc\nd\ne\nf\ng\n";
    const CURRENT: &str = "a\nB1\nc\nd\nE\nf\ng\nown\n";
    const INCOMING: &str = "zero\na\nB2\nB3\nc\nd\nE\nf\n";

    fn kinds(merge: &Merge3) -> Vec<ChunkKind> {
        merge.chunks.iter().map(|chunk| chunk.kind).collect()
    }

    #[test]
    fn passages_are_told_apart_by_who_changed_them() {
        use ChunkKind::*;
        let merge = Merge3::new(BASE, CURRENT, INCOMING);
        assert_eq!(kinds(&merge), [Incoming, Same, Conflict, Same, Both, Same, Conflict], "a change right beside another is a conflict");
        assert_eq!((merge.chunks[2].current.clone(), merge.chunks[2].incoming.clone()), (1..2, 2..4));
        assert_eq!((merge.chunks[6].base.clone(), merge.chunks[6].current.clone(), merge.chunks[6].incoming.clone()), (6..7, 6..8, 8..8));
        assert_eq!(merge.open(), 2);
        assert!(kinds(&Merge3::new("a\n", "a\n", "a\n")) == [Same] && Merge3::new("", "", "").rows().is_empty());
    }

    #[test]
    fn the_result_follows_what_is_taken() {
        let mut merge = Merge3::new(BASE, CURRENT, INCOMING);
        assert_eq!(merge.rows().len(), 1 + 1 + 2 + 2 + 1 + 1 + 2);
        merge.toggle(2, MergeSide::Incoming);
        merge.toggle(2, MergeSide::Current);
        assert_eq!(merge.chunks[2].taken, Taken::IncomingCurrent);
        merge.toggle(0, MergeSide::Incoming);
        assert_eq!(merge.text(("HEAD", "topic")), "a\nB2\nB3\nB1\nc\nd\nE\nf\n<<<<<<< HEAD\ng\nown\n=======\n>>>>>>> topic\n");
        merge.take_open(Taken::Current);
        merge.toggle(2, MergeSide::Incoming);
        assert_eq!((merge.open(), merge.text(("", "")).as_str()), (0, "a\nB1\nc\nd\nE\nf\ng\nown\n"));
        merge.toggle(2, MergeSide::Current);
        assert_eq!(merge.open(), 1, "with neither side it is to be decided again");
        merge.take(2, Taken::Base);
        assert_eq!(merge.text(("", "")).lines().nth(1), Some("b"));
    }

    #[test]
    fn a_file_added_on_both_sides_has_no_common_text() {
        let merge = Merge3::new("", "x\r\nsame\r\n", "y\nsame");
        assert_eq!(kinds(&merge), [ChunkKind::Conflict]);
        assert_eq!(merge.current.line(0), "x");
    }
}
