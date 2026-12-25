//! The scroll bar of an editor, and on it where in the file problems and
//! the matches of the last search are.

use super::editor::{EditorFrame, SCROLLBAR_WIDTH};
use super::painter::Painter;
use aide_runner::{Problem, Severity};
use aide_text::RopeExt;
use aide_ui::Rect;

/// What a mark stands for; of several at one place the last one shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Mark {
    Match,
    Warning,
    Error,
}

const MARK_HEIGHT: f32 = 3.0;

/// The marks for `rows` on a bar of `height` pixels for `total` rows, as
/// one at most for each pixel.
fn marks(height: usize, total: usize, rows: impl Iterator<Item = (usize, Mark)>) -> Vec<(usize, Mark)> {
    let mut places: Vec<Option<Mark>> = Vec::new();

    for (row, mark) in rows {
        // Most files have none.
        places.resize(height, None);
        let place = places.get_mut(row * height / total.max(1));

        if let Some(place) = place {
            *place = (*place).max(Some(mark));
        }
    }

    places.into_iter().enumerate().filter_map(|(at, mark)| Some((at, mark?))).collect()
}

fn mark_of(severity: Severity) -> Option<Mark> {
    match severity {
        Severity::Error => Some(Mark::Error),
        Severity::Warning => Some(Mark::Warning),
        Severity::Info | Severity::Hint => None,
    }
}

/// Paints the bar with the marks of `problems` and of the lines `found`.
pub(super) fn paint(frame: &EditorFrame, painter: &mut Painter, (problems, found): (&[Problem], &[u32])) {
    let folds = &frame.view.folds;
    let lines = frame.document.rope().line_count();
    let total = lines - folds.hidden() + frame.view.visible_lines.saturating_sub(1);
    let track = Rect::new(frame.area.right() - SCROLLBAR_WIDTH, frame.area.y, SCROLLBAR_WIDTH, frame.area.h);

    if let Some(thumb) = crate::mouse::thumb(track, (folds.row_of(frame.view.scroll_line), frame.view.visible_lines, total)) {
        painter.fill(Rect::new(thumb.x + 3.0, thumb.y, thumb.w - 6.0, thumb.h), painter.theme.hover);
    }

    let problems = problems.iter().filter_map(|problem| Some((problem.line.saturating_sub(1), mark_of(problem.severity)?)));
    let all = found.iter().map(|line| (*line as usize, Mark::Match)).chain(problems);
    let rows = all.filter(|(line, _)| *line < lines).map(|(line, mark)| (folds.row_of(line), mark));

    for (at, mark) in marks(track.h.max(0.0) as usize, total, rows) {
        let (color, inset) = match mark {
            Mark::Match => (painter.theme.accent, 4.0),
            Mark::Warning => (painter.theme.warning, 2.0),
            Mark::Error => (painter.theme.error, 2.0),
        };
        let place = Rect::new(track.x + inset, track.y + at as f32, track.w - inset * 2.0, MARK_HEIGHT).intersect(&track);
        painter.fill(place, color);
        painter.scene.node("scroll-mark", &format!("{mark:?}"), place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find::Query;
    use crate::ide::Ide;
    use crate::services::test_services;
    use aide_editor::EditorAction;
    use aide_workspace::MemoryFs;

    #[test]
    fn the_worst_of_a_place_shows() {
        let rows = [(0, Mark::Match), (50, Mark::Error), (51, Mark::Warning), (99, Mark::Match)];
        assert_eq!(marks(10, 100, rows.into_iter()), [(0, Mark::Match), (5, Mark::Error), (9, Mark::Match)]);
        assert!(marks(10, 0, [].into_iter()).is_empty());
    }

    fn shown(ide: &mut Ide) -> Vec<String> {
        ide.paint();
        ide.scene.nodes.iter().filter(|node| node.role == "scroll-mark").map(|node| node.label.clone()).collect()
    }

    #[test]
    fn problems_and_matches_are_marked_in_the_file_in_view() {
        let text = "one\ntwo\n".repeat(200) + "needle\n";
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.txt", &text).with_file("/w/b.txt", "needle\nneedle\n")));
        ide.open_file("/w/a.txt").unwrap();
        assert!(shown(&mut ide).is_empty());
        let problem =
            |line: usize, severity: Severity| Problem { severity, message: String::new(), path: "/w/a.txt".into(), line, column: 1, source: String::new() };
        ide.run.problems = vec![problem(3, Severity::Error), problem(200, Severity::Warning), problem(300, Severity::Hint), problem(9999, Severity::Error)];
        ide.mark_matches(&Query { text: "needle".into(), ..Default::default() });
        assert_eq!(shown(&mut ide), ["Error", "Warning", "Match"]);
        ide.open_file("/w/b.txt").unwrap();
        assert_eq!(shown(&mut ide), ["Match", "Match"], "the other file has its own");
        ide.edit(EditorAction::CollapseSelections);
        assert!(shown(&mut ide).is_empty());
    }
}
