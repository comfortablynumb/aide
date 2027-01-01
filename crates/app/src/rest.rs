//! Resting: an instance nobody has used for a while stops its language
//! servers, which hold far more memory than the IDE itself (gigabytes
//! for a large project), and starts them again at the next key press,
//! click or tool call. With several projects open, only the ones in use
//! pay for code insight.

use crate::ide::Ide;

/// Minutes without use after which the servers stop, unless the
/// settings say otherwise.
pub const DEFAULT_IDLE_MINUTES: u64 = 30;

/// When the instance was used last and whether its servers rest.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Rest {
    /// `None` until the first tick: starting the instance is a use.
    pub last_used_ms: Option<u64>,
    pub resting: bool,
}

impl Ide {
    /// Milliseconds without use after which the servers stop; `None`
    /// when the settings turn resting off (`idle_minutes = 0`).
    fn rest_after_ms(&self) -> Option<u64> {
        let (project, user) = (&self.settings.project.language_servers, &self.settings.user.language_servers);
        let minutes = project.idle_minutes.or(user.idle_minutes).unwrap_or(DEFAULT_IDLE_MINUTES);
        (minutes > 0).then(|| minutes * 60_000)
    }

    /// Something the instance does by itself that needs the servers or
    /// shows that it is in use: a program running, a debug session, the
    /// agent at work.
    fn works_alone(&self) -> bool {
        self.run.running.is_some() || self.debug.is_active() || self.agents().any(|agent| agent.is_busy()) || !self.pending.is_empty()
    }

    /// The instance was used: by a key, a click, the wheel or a tool.
    pub(crate) fn note_use(&mut self) {
        self.lsp.rest.last_used_ms = Some(self.services.clock.now_ms());

        if self.lsp.rest.resting {
            self.lsp.rest.resting = false;
            self.restart_language_servers();
        }
    }

    /// Stops the language servers once the instance was left alone long
    /// enough. Problems already listed stay until the servers return.
    pub(crate) fn rest_tick(&mut self) {
        let now = self.services.clock.now_ms();
        self.stop_unused_servers();

        if self.works_alone() || self.lsp.rest.last_used_ms.is_none() {
            self.lsp.rest.last_used_ms = Some(now);
        }

        let Some(limit) = self.rest_after_ms().filter(|_| !self.lsp.rest.resting && !self.lsp.status().is_empty()) else {
            return;
        };

        if now.saturating_sub(self.lsp.rest.last_used_ms.unwrap_or(now)) < limit {
            return;
        }

        self.lsp.stop_all();
        self.lsp.rest.resting = true;
        self.set_status(format!("Language servers paused after {} minutes without use; they start again when you return", limit / 60_000));
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services_with, ManualClock};
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide(settings: &str) -> (Ide, Arc<ManualClock>) {
        let fs = MemoryFs::new().with_file("/w/main.rs", "fn main() {}\n").with_file("/w/.aide/settings.toml", settings);
        let host = MockProcessHost::new().installed("rust-analyzer").on("rust-analyzer", MockRun::ok(""));
        let mut services = test_services_with(fs, host);
        let clock = Arc::new(ManualClock::default());
        clock.advance_ms(1_000_000);
        services.clock = clock.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/main.rs").unwrap();
        (ide, clock)
    }

    #[test]
    fn servers_stop_when_unused_and_return_with_the_next_use() {
        let (mut ide, clock) = ide("");
        ide.note_use();
        assert_eq!(ide.lsp.status().len(), 1);
        clock.advance_ms(29 * 60_000);
        ide.rest_tick();
        assert!(!ide.lsp.rest.resting && ide.lsp.status().len() == 1);
        clock.advance_ms(60_000);
        ide.rest_tick();
        assert!(ide.lsp.rest.resting && ide.lsp.status().is_empty());
        ide.rest_tick();
        ide.note_use();
        assert!(!ide.lsp.rest.resting && ide.lsp.status().len() == 1);
    }

    #[test]
    fn an_instance_that_was_just_started_does_not_rest() {
        let (mut ide, clock) = ide("");
        ide.rest_tick();
        assert!(!ide.lsp.rest.resting && ide.lsp.status().len() == 1, "the servers of a restored session keep running");
        clock.advance_ms(30 * 60_000);
        ide.rest_tick();
        assert!(ide.lsp.rest.resting, "the time is counted from the start");
    }

    #[test]
    fn settings_change_the_time_or_turn_resting_off() {
        let (mut ide, clock) = ide("[language_servers]\nidle_minutes = 2\n");
        ide.note_use();
        clock.advance_ms(2 * 60_000);
        ide.rest_tick();
        assert!(ide.lsp.rest.resting);
        let (mut ide, clock) = self::ide("[language_servers]\nidle_minutes = 0\n");
        ide.note_use();
        clock.advance_ms(600 * 60_000);
        ide.rest_tick();
        assert!(!ide.lsp.rest.resting && ide.lsp.status().len() == 1);
    }
}
