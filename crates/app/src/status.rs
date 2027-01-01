//! The memory reading at the right end of the status bar.

use crate::ide::Ide;

/// How often the memory reading is refreshed.
pub const MEMORY_EVERY_MS: u64 = 2000;
const MB: u64 = 1024 * 1024;

/// State of what the IDE asks the operating system for.
#[derive(Default)]
pub struct OsState {
    /// Tells what is being loaded, while the splash window is shown.
    pub(crate) loading: Option<aide_gfx::Say>,
    /// The memory reading of the status bar.
    pub memory: MemoryMeter,
    /// The system file dialog, when one is open.
    pub picker: crate::projects::Picker,
    /// The recent projects as last read, for the empty editor area.
    pub recent: Vec<String>,
    /// Whether this instance lists its project on the taskbar: it has a
    /// window, and the system has such a list.
    pub taskbar: bool,
    /// When the window came to the front, until that counts as a use.
    pub(crate) focused_ms: Option<u64>,
    /// The measurements of developer mode (`--dev`); idle otherwise.
    pub dev: crate::dev::Profiler,
    /// Whether the system is set to light colours.
    pub light: bool,
    /// The fonts to choose from.
    pub fonts: crate::appearance::FontCatalog,
    /// Files being pasted into the tree.
    pub(crate) pasting: crate::tree_clipboard::Pasting,
    /// Looks for files other programs add to the project or delete.
    pub(crate) tree_watch: crate::tree_watch::TreeWatch,
    /// Whether the programs of the folder may run.
    pub(crate) trust: crate::trust::Trust,
    /// What the user was told while another program was in front.
    pub(crate) news: crate::news::NewsState,
    /// Whether a newer AIDE was released.
    pub updates: crate::updates::Updates,
}

/// The last reading and when it was taken.
#[derive(Debug, Clone, Copy, Default)]
pub struct MemoryMeter {
    bytes: Option<u64>,
    read_at_ms: Option<u64>,
}

impl MemoryMeter {
    /// `184 MB`, or `1.3 GB` from a gigabyte on; `None` where the system
    /// does not tell.
    pub fn label(&self) -> Option<String> {
        let megabytes = self.bytes? / MB;

        Some(match megabytes >= 1024 {
            true => format!("{:.1} GB", megabytes as f64 / 1024.0),
            false => format!("{megabytes} MB"),
        })
    }
}

impl Ide {
    /// Reads the memory use again when the last reading is old enough;
    /// repaints only when the number shown changes.
    pub(crate) fn memory_tick(&mut self) {
        let now = self.services.clock.now_ms();

        if self.os.memory.read_at_ms.is_some_and(|read| now.saturating_sub(read) < MEMORY_EVERY_MS) {
            return;
        }

        let before = self.os.memory.label();
        self.os.memory = MemoryMeter { bytes: self.services.system.memory_bytes(), read_at_ms: Some(now) };

        if self.os.memory.label() != before {
            self.request_redraw();
        }

        self.refresh_recent_projects();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, TestSystem};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    #[test]
    fn formats_megabytes_and_gigabytes() {
        let meter = |bytes| MemoryMeter { bytes, read_at_ms: None }.label();
        assert_eq!(meter(Some(184 * MB + 5)), Some("184 MB".to_string()));
        assert_eq!(meter(Some(1331 * MB)), Some("1.3 GB".to_string()));
        assert_eq!(meter(None), None);
    }

    #[test]
    fn reads_once_per_interval() {
        let mut services = test_services(MemoryFs::new());
        let system = Arc::new(TestSystem::with_memory(300 * MB));
        services.system = system.clone();
        let mut ide = Ide::new(services);
        ide.take_redraw();
        ide.memory_tick();
        assert_eq!((ide.os.memory.label().as_deref(), ide.take_redraw()), (Some("300 MB"), true));
        system.set_memory(900 * MB);
        ide.memory_tick();
        assert_eq!((ide.os.memory.label().as_deref(), ide.take_redraw()), (Some("300 MB"), false), "too soon to read again");
        ide.os.memory.read_at_ms = Some(0);
        ide.memory_tick();
        assert_eq!(ide.os.memory.label().as_deref(), Some("900 MB"));
    }
}
