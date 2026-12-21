//! The icons of the buttons, drawn from their own pixels. A symbol taken
//! from a font shows as an empty box on a system whose fonts lack it.

use super::painter::Painter;
use aide_ui::{Color, Rect};

/// Width and height of an icon, in logical pixels.
pub const ICON_SIZE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Run,
    Debug,
    Build,
    Stop,
    Search,
    Settings,
    Folder,
    OpenFolder,
    Problems,
    Terminal,
    Branch,
    BottomPanel,
    /// The tick of a checked box.
    Check,
}

/// A row of an icon: `#` is drawn.
type Rows = [&'static str; ICON_SIZE];

const RUN: Rows = [
    "................",
    "....#...........",
    "....###.........",
    "....####........",
    "....######......",
    "....#######.....",
    "....#########...",
    "....##########..",
    "....##########..",
    "....#########...",
    "....#######.....",
    "....######......",
    "....####........",
    "....###.........",
    "....#...........",
    "................",
];

const DEBUG: Rows = [
    "................",
    "....#......#....",
    ".....#....#.....",
    "......####......",
    ".....######.....",
    ".#..###..###..#.",
    "..#.###..###.#..",
    "...####..####...",
    "....###..###....",
    ".######..######.",
    "....###..###....",
    "...####..####...",
    "..#.###..###.#..",
    ".#...######...#.",
    "......####......",
    "................",
];

const BUILD: Rows = [
    "................",
    "........###.....",
    ".......#####....",
    "......#######...",
    ".....#########..",
    "......#########.",
    ".......####.###.",
    "......####...#..",
    ".....####.......",
    "....####........",
    "...####.........",
    "..####..........",
    ".####...........",
    ".###............",
    "................",
    "................",
];

const STOP: Rows = [
    "................",
    "................",
    "................",
    "...##########...",
    "...##########...",
    "...##########...",
    "...##########...",
    "...##########...",
    "...##########...",
    "...##########...",
    "...##########...",
    "...##########...",
    "...##########...",
    "................",
    "................",
    "................",
];

const SEARCH: Rows = [
    "................",
    "....#####.......",
    "...##...##......",
    "..##.....##.....",
    "..#.......#.....",
    "..#.......#.....",
    "..#.......#.....",
    "..##.....##.....",
    "...##...###.....",
    "....########....",
    ".........####...",
    "..........####..",
    "...........###..",
    "............#...",
    "................",
    "................",
];

const SETTINGS: Rows = [
    "................",
    "......####......",
    "..##..####..##..",
    "..############..",
    "...##########...",
    "...####..####...",
    ".####......####.",
    ".####......####.",
    ".####......####.",
    ".####......####.",
    "...####..####...",
    "...##########...",
    "..############..",
    "..##..####..##..",
    "......####......",
    "................",
];

const FOLDER: Rows = [
    "................",
    "................",
    ".######.........",
    ".########.......",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    "................",
    "................",
    "................",
];

const OPEN_FOLDER: Rows = [
    "................",
    "................",
    ".######.........",
    ".########.......",
    ".############...",
    ".############...",
    ".##.............",
    ".##.############",
    ".#.#############",
    ".#.############.",
    "..#############.",
    "..############..",
    ".#############..",
    "................",
    "................",
    "................",
];

const PROBLEMS: Rows = [
    "................",
    ".......##.......",
    ".......##.......",
    "......####......",
    ".....##..##.....",
    ".....##..##.....",
    "....###..###....",
    "....###..###....",
    "...####..####...",
    "...####..####...",
    "..############..",
    "..#####..#####..",
    ".######..######.",
    ".##############.",
    "................",
    "................",
];

const TERMINAL: Rows = [
    "................",
    "................",
    "................",
    "..##............",
    "...##...........",
    "....##..........",
    ".....##.........",
    "......##........",
    ".....##.........",
    "....##..........",
    "...##...........",
    "..##....######..",
    "........######..",
    "................",
    "................",
    "................",
];

const BRANCH: Rows = [
    "................",
    "..###......###..",
    "..###......###..",
    "..###......###..",
    "...#........#...",
    "...#........#...",
    "...#.......##...",
    "...#......##....",
    "...########.....",
    "...#............",
    "...#............",
    "...#............",
    "..###...........",
    "..###...........",
    "..###...........",
    "................",
];

const BOTTOM_PANEL: Rows = [
    "................",
    "................",
    ".##############.",
    ".#............#.",
    ".#............#.",
    ".#............#.",
    ".#............#.",
    ".#............#.",
    ".#............#.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    "................",
    "................",
];

/// A stretch of drawn pixels in one row of an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub row: usize,
    pub start: usize,
    pub len: usize,
}

const CHECK: Rows = [
    "................",
    "................",
    "................",
    "................",
    "...........##...",
    "..........###...",
    ".........###....",
    "...##...###.....",
    "...###.###......",
    "....#####.......",
    ".....###........",
    "......#.........",
    "................",
    "................",
    "................",
    "................",
];

impl Icon {
    fn rows(self) -> &'static Rows {
        match self {
            Icon::Run => &RUN,
            Icon::Debug => &DEBUG,
            Icon::Build => &BUILD,
            Icon::Stop => &STOP,
            Icon::Search => &SEARCH,
            Icon::Settings => &SETTINGS,
            Icon::Folder => &FOLDER,
            Icon::OpenFolder => &OPEN_FOLDER,
            Icon::Problems => &PROBLEMS,
            Icon::Terminal => &TERMINAL,
            Icon::Branch => &BRANCH,
            Icon::BottomPanel => &BOTTOM_PANEL,
            Icon::Check => &CHECK,
        }
    }

    /// The drawn pixels as stretches, one rectangle each.
    pub fn runs(self) -> Vec<Run> {
        let mut runs = Vec::new();

        for (row, pixels) in self.rows().iter().enumerate() {
            let mut start = None;

            for (column, pixel) in pixels.bytes().chain(std::iter::once(b'.')).enumerate() {
                match (pixel == b'#', start) {
                    (true, None) => start = Some(column),
                    (false, Some(from)) => {
                        runs.push(Run { row, start: from, len: column - from });
                        start = None;
                    }
                    _ => {}
                }
            }
        }

        runs
    }
}

impl Painter<'_> {
    /// Draws `icon` in the middle of `rect`.
    pub fn icon(&mut self, rect: Rect, icon: Icon, color: Color) {
        let size = ICON_SIZE as f32;
        let (left, top) = (rect.x + ((rect.w - size) / 2.0).round(), rect.y + ((rect.h - size) / 2.0).round());

        for run in icon.runs() {
            self.scene.rect(Rect::new(left + run.start as f32, top + run.row as f32, run.len as f32, 1.0), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_ICONS: [Icon; 13] = [
        Icon::Check,
        Icon::Run,
        Icon::Debug,
        Icon::Build,
        Icon::Stop,
        Icon::Search,
        Icon::Settings,
        Icon::Folder,
        Icon::OpenFolder,
        Icon::Problems,
        Icon::Terminal,
        Icon::Branch,
        Icon::BottomPanel,
    ];

    #[test]
    fn every_icon_is_a_square_of_pixels_with_something_drawn() {
        for icon in ALL_ICONS {
            assert!(icon.rows().iter().all(|row| row.len() == ICON_SIZE && row.bytes().all(|pixel| matches!(pixel, b'#' | b'.'))), "{icon:?}");
            assert!(icon.runs().len() > 3, "{icon:?}");
        }
    }

    #[test]
    fn neighbouring_pixels_of_a_row_make_one_rectangle() {
        let runs = Icon::Terminal.runs();
        assert_eq!(runs[0], Run { row: 3, start: 2, len: 2 });
        assert_eq!(runs.last(), Some(&Run { row: 12, start: 8, len: 6 }));
        assert_eq!(Icon::Stop.runs().len(), 10, "one rectangle a row");
        let ring = Icon::BottomPanel.runs();
        assert_eq!(ring.iter().filter(|run| run.row == 3).count(), 2, "both sides of the frame");
    }
}
