//! Developer mode (`aide --dev`), for working on AIDE itself: timers
//! around the hot paths, marks of the start-up stages, and benchmarks
//! that feed real input events through the real frame loop. Without the
//! flag nothing is measured and the `dev.*` tools do not exist.

use crate::ide::Ide;
use aide_ui::{InputEvent, Key, KeyPress, Modifiers, Point};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

/// Samples kept per timer for the percentiles.
const KEPT: usize = 2048;

/// All samples of one timer, in microseconds.
#[derive(Default)]
struct Stat {
    count: u64,
    total: u64,
    max: u64,
    recent: VecDeque<u64>,
}

/// What a timer measured, as tools see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Timing {
    pub name: String,
    pub count: u64,
    pub mean_us: u64,
    pub p50_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
    pub last_us: u64,
    pub total_ms: u64,
}

impl Stat {
    fn add(&mut self, micros: u64) {
        self.count += 1;
        self.total += micros;
        self.max = self.max.max(micros);
        self.recent.push_back(micros);

        if self.recent.len() > KEPT {
            self.recent.pop_front();
        }
    }

    fn timing(&self, name: &str) -> Timing {
        let mut sorted: Vec<u64> = self.recent.iter().copied().collect();
        sorted.sort_unstable();
        let at = |percent: usize| sorted.get((sorted.len() * percent / 100).min(sorted.len().saturating_sub(1))).copied().unwrap_or(0);
        Timing {
            name: name.to_string(),
            count: self.count,
            mean_us: self.total / self.count.max(1),
            p50_us: at(50),
            p95_us: at(95),
            p99_us: at(99),
            max_us: self.max,
            last_us: self.recent.back().copied().unwrap_or(0),
            total_ms: self.total / 1000,
        }
    }
}

/// A stage of the start-up: when it was reached and the memory then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mark {
    pub stage: String,
    pub at_ms: u64,
    pub memory_mb: Option<u64>,
}

/// What a benchmark feeds into the IDE, one event per frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BenchAction {
    /// Types code-like text at the caret.
    Type,
    /// Scrolls the editor down three lines at a time.
    Scroll,
    /// Moves the caret down a line.
    CaretDown,
    /// Moves the mouse across the window.
    MouseMove,
}

/// The measurements of developer mode.
#[derive(Default)]
pub struct Profiler {
    enabled: bool,
    stats: BTreeMap<String, Stat>,
    marks: Vec<Mark>,
    started_us: u64,
    /// When the oldest input not yet shown in a frame arrived.
    input_at: Option<u64>,
    /// Events a running benchmark still has to feed.
    bench: VecDeque<InputEvent>,
}

impl Profiler {
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn record(&mut self, name: &str, micros: u64) {
        if self.enabled {
            self.stats.entry(name.to_string()).or_default().add(micros);
        }
    }

    /// The timers whose name starts with `prefix`, slowest total first.
    pub fn timings(&self, prefix: &str) -> Vec<Timing> {
        let mut timings: Vec<Timing> = self.stats.iter().filter(|(name, _)| name.starts_with(prefix)).map(|(name, stat)| stat.timing(name)).collect();
        timings.sort_by_key(|timing| std::cmp::Reverse(timing.total_ms));
        timings
    }

    pub fn reset(&mut self) {
        self.stats.clear();
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    pub fn bench_running(&self) -> bool {
        !self.bench.is_empty()
    }
}

/// Times the steps of one piece of work: each [`Laps::lap`] is the time
/// since the one before. Does nothing outside developer mode.
pub(crate) struct Laps {
    clock: Option<std::sync::Arc<dyn aide_text::Clock>>,
    last: u64,
    laps: Vec<(&'static str, u64)>,
}

impl Laps {
    pub(crate) fn lap(&mut self, name: &'static str) {
        if let Some(clock) = &self.clock {
            let now = clock.now_us();
            self.laps.push((name, now.saturating_sub(self.last)));
            self.last = now;
        }
    }
}

const TYPED: &str = "let value = compute(index, &items) + offset; // typed by the benchmark\n";

fn key(key: Key, text: Option<char>) -> InputEvent {
    InputEvent::Key(KeyPress { key, modifiers: Modifiers::NONE, text: text.map(String::from) })
}

fn typed(c: char) -> InputEvent {
    match c {
        '\n' => key(Key::Enter, None),
        ' ' => key(Key::Space, Some(' ')),
        c => key(Key::Char(c.to_ascii_lowercase()), Some(c)),
    }
}

/// The events of a benchmark for a window of `size`.
fn bench_events(action: BenchAction, count: usize, size: Point) -> VecDeque<InputEvent> {
    let middle = Point::new(size.x * 0.6, size.y * 0.4);
    let event = |step: usize| match action {
        BenchAction::Type => typed(TYPED.chars().nth(step % TYPED.chars().count()).unwrap_or('x')),
        BenchAction::Scroll => InputEvent::Scroll { position: middle, dx: 0.0, dy: 3.0 },
        BenchAction::CaretDown => key(Key::Down, None),
        BenchAction::MouseMove => {
            InputEvent::MouseMove { position: Point::new((step * 7 % size.x.max(1.0) as usize) as f32, (step * 3 % size.y.max(1.0) as usize) as f32) }
        }
    };
    (0..count).map(event).collect()
}

fn kind_of(event: &InputEvent) -> &'static str {
    match event {
        InputEvent::Key(_) | InputEvent::ShiftTap | InputEvent::Compose(_) | InputEvent::Modifiers(_) => "input.key",
        InputEvent::MouseMove { .. } => "input.mouse_move",
        InputEvent::Scroll { .. } => "input.scroll",
        InputEvent::MouseDown { .. } | InputEvent::MouseUp { .. } => "input.click",
        InputEvent::Resize { .. } | InputEvent::Focus(_) | InputEvent::Zoom(_) | InputEvent::DropFile(_) => "input.window",
    }
}

impl Ide {
    /// Turns developer mode on: timers run and the `dev.*` tools exist.
    /// `started_us` is when the process began its work.
    pub fn enable_dev(&mut self, started_us: u64) {
        self.os.dev.enabled = true;
        self.os.dev.started_us = started_us;
        self.registry = std::rc::Rc::new(crate::commands::build_registry_with_dev());
    }

    /// Starts a timer; `None` (and no clock read) outside developer mode.
    pub(crate) fn timer(&self) -> Option<u64> {
        self.os.dev.enabled.then(|| self.services.clock.now_us())
    }

    /// Records the time since `started` under `name`.
    pub(crate) fn timed(&mut self, name: &str, started: Option<u64>) {
        if let Some(started) = started {
            let spent = self.services.clock.now_us().saturating_sub(started);
            self.os.dev.record(name, spent);
        }
    }

    /// Starts timing the steps of a piece of work.
    pub(crate) fn laps(&self) -> Laps {
        let clock = self.os.dev.enabled.then(|| self.services.clock.clone());
        let last = clock.as_ref().map_or(0, |clock| clock.now_us());
        Laps { clock, last, laps: Vec::new() }
    }

    pub(crate) fn record_laps(&mut self, laps: Laps) {
        for (name, micros) in laps.laps {
            self.os.dev.record(name, micros);
        }
    }

    /// Notes that a start-up stage was reached, with the memory in use.
    pub fn dev_mark(&mut self, stage: &str) {
        if !self.os.dev.enabled {
            return;
        }

        let at_ms = self.services.clock.now_us().saturating_sub(self.os.dev.started_us) / 1000;
        let memory_mb = self.services.system.memory_bytes().map(|bytes| bytes / (1024 * 1024));
        self.os.dev.marks.push(Mark { stage: stage.to_string(), at_ms, memory_mb });
    }

    /// Handles an input event, timed by its kind.
    pub fn handle_input(&mut self, event: InputEvent) {
        let started = self.timer();
        let kind = kind_of(&event);
        let waiting = self.os.dev.input_at;
        self.os.dev.input_at = waiting.or(started);
        self.dispatch_input(event);

        // An input that changes nothing on screen has no frame to wait
        // for: the latency of the next frame is not its latency.
        if waiting.is_none() && !self.dirty {
            self.os.dev.input_at = None;
        }

        self.timed(kind, started);
    }

    /// A frame reached the screen (or, headless, was painted): `build`
    /// and `render` are the microseconds spent painting the scene and
    /// drawing it. Feeds the next event of a running benchmark.
    pub fn frame_presented(&mut self, times: aide_gfx::FrameTimes) {
        if !self.os.dev.enabled {
            return;
        }

        let stages = times.stages;
        let frame = [("build", times.build_us), ("render", times.render_us), ("acquire", times.acquire_us), ("present", times.present_us)];
        let drawing = [("quads", stages.quads_us), ("text", stages.text_us), ("submit", stages.submit_us), ("trim", stages.trim_us)];
        let parts = frame.into_iter().chain(drawing);

        for (part, micros) in parts {
            self.os.dev.record(&format!("frame.{part}"), micros);
        }

        let input_at = self.os.dev.input_at.take();
        self.timed("latency.input_to_frame", input_at);

        if self.os.dev.marks.iter().all(|mark| mark.stage != "first_frame") {
            self.dev_mark("first_frame");
        }

        if let Some(event) = self.os.dev.bench.pop_front() {
            self.handle_input(event);
            self.tick();
            // An event that changes nothing (a mouse move over plain
            // text) asks for no frame; the benchmark needs the next one.
            self.request_redraw();
        }
    }

    /// Starts a benchmark: `count` events, one per frame. The timers are
    /// reset first, so that they show the benchmark alone.
    pub fn start_bench(&mut self, action: BenchAction, count: usize) {
        self.os.dev.reset();
        self.os.dev.input_at = None;
        self.os.dev.bench = bench_events(action, count, self.size);
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "fn main() {}\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide
    }

    #[test]
    fn a_benchmark_goes_on_after_events_that_change_nothing_on_screen() {
        let mut ide = ide();
        ide.enable_dev(0);
        ide.start_bench(BenchAction::MouseMove, 3);
        ide.take_redraw();
        ide.frame_presented(aide_gfx::FrameTimes { build_us: 10, render_us: 20, ..Default::default() });
        assert!(ide.take_redraw(), "the next frame is asked for");
        ide.frame_presented(aide_gfx::FrameTimes { build_us: 10, render_us: 20, ..Default::default() });
        ide.frame_presented(aide_gfx::FrameTimes { build_us: 10, render_us: 20, ..Default::default() });
        assert!(!ide.os.dev.bench_running());
    }

    #[test]
    fn latency_is_counted_only_from_inputs_that_change_the_screen() {
        let mut ide = ide();
        ide.enable_dev(0);
        ide.paint();
        let editor = Point::new(700.0, 300.0);
        ide.handle_input(InputEvent::MouseMove { position: editor });
        ide.frame_presented(aide_gfx::FrameTimes::default());
        ide.take_redraw();
        ide.handle_input(InputEvent::MouseMove { position: Point::new(editor.x + 1.0, editor.y) });
        assert!(!ide.dirty && ide.os.dev.input_at.is_none(), "nothing changed: no frame will follow");
        ide.handle_input(typed('x'));
        assert!(ide.dirty && ide.os.dev.input_at.is_some());
    }

    #[test]
    fn nothing_is_measured_and_no_dev_tool_exists_without_developer_mode() {
        let mut ide = ide();
        ide.handle_input(typed('x'));
        ide.frame_presented(aide_gfx::FrameTimes { build_us: 10, render_us: 20, ..Default::default() });
        ide.dev_mark("stage");
        assert!(ide.timer().is_none() && ide.os.dev.timings("").is_empty() && ide.os.dev.marks().is_empty());
        assert!(ide.registry().get("dev.timings").is_none());
    }

    #[test]
    fn developer_mode_times_input_and_frames() {
        let mut ide = ide();
        ide.enable_dev(0);
        assert!(ide.registry().get("dev.timings").is_some());
        ide.handle_input(typed('x'));
        ide.frame_presented(aide_gfx::FrameTimes { build_us: 10, render_us: 20, ..Default::default() });
        let names: Vec<String> = ide.os.dev.timings("").into_iter().map(|timing| timing.name).collect();
        assert!(["frame.build", "frame.render", "input.key", "latency.input_to_frame"].iter().all(|name| names.contains(&name.to_string())), "{names:?}");
        assert_eq!(ide.os.dev.timings("frame.render")[0].max_us, 20);
        assert_eq!(ide.os.dev.marks()[0].stage, "first_frame");
    }

    #[test]
    fn a_benchmark_feeds_one_event_per_frame() {
        let mut ide = ide();
        ide.enable_dev(0);
        ide.start_bench(BenchAction::Type, 3);
        assert!(ide.os.dev.bench_running());

        for _ in 0..3 {
            ide.frame_presented(aide_gfx::FrameTimes { build_us: 1, render_us: 1, ..Default::default() });
        }

        assert!(!ide.os.dev.bench_running());
        assert_eq!(ide.os.dev.timings("input.key")[0].count, 3);
        assert!(ide.editors.active_document().unwrap().rope().to_string().starts_with("letfn main"));
    }

    #[test]
    fn percentiles_come_from_the_samples() {
        let mut stat = Stat::default();
        (1..=100).for_each(|micros| stat.add(micros));
        let timing = stat.timing("t");
        assert_eq!((timing.count, timing.mean_us, timing.p50_us, timing.p95_us, timing.max_us, timing.last_us), (100, 50, 51, 96, 100, 100));
    }
}
