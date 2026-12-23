//! Tells when a newer AIDE was released. Once a day the page of the
//! latest release is asked for with `curl`; nothing about the user or the
//! project is sent, and nothing is downloaded or installed.

use crate::ide::Ide;
use crate::menu::{ContextMenu, MenuAction, MenuItem};
use aide_process::{CommandSpec, ProcessHost};
use aide_ui::Point;
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{channel, Receiver};

const LATEST: &str = "https://github.com/comfortablynumb/aide/releases/latest";
/// What the address of a release ends with, before its version.
const TAG: &str = "/releases/tag/v";
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const HOUR_MS: u64 = 60 * 60 * 1000;
const INSTALL: &str = if cfg!(windows) {
    "irm https://raw.githubusercontent.com/comfortablynumb/aide/main/install.ps1 | iex"
} else {
    "curl -fsSL https://raw.githubusercontent.com/comfortablynumb/aide/main/install.sh | sh"
};
/// Label, command and whether a line is drawn above.
const MENU: [(&str, &str, bool); 3] = [
    ("See What Is New", "help.open_release", false),
    ("Copy the Install Command", "help.copy_install_command", false),
    ("Skip This Version", "help.skip_update", true),
];

/// `updates.json` in the user folder, shared by all windows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Remembered {
    checked_ms: u64,
    latest: Option<String>,
    skipped: Option<String>,
}

#[derive(Default)]
pub struct Updates {
    /// The newer version that is offered in the status bar.
    pub offered: Option<String>,
    /// When to look next, in milliseconds since 1970; 0 before the first look.
    next_ms: u64,
    inbox: Option<Receiver<Result<String, String>>>,
    /// The user asked, and wants to hear the answer whatever it is.
    asked: bool,
}

/// The three numbers of `1.2.3`; nothing else counts as a version.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

fn is_newer(version: &str, than: &str) -> bool {
    numbers(version).zip(numbers(than)).is_some_and(|(version, than)| version > than)
}

/// The version in the headers of the answer, which sends the browser on
/// to the page of the latest release.
fn version_in(headers: &str) -> Option<String> {
    let location = headers.lines().find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("location")))?.1;
    let version = location.trim().rsplit_once(TAG)?.1;
    numbers(version).map(|_| version.to_string())
}

fn latest_version(processes: &dyn ProcessHost) -> Result<String, String> {
    let spec = CommandSpec::new("curl").args(["--silent", "--show-error", "--head", "--max-time", "15", LATEST]);
    let answer = processes.capture(&spec).map_err(|error| error.to_string())?;

    match answer.success() {
        true => version_in(&answer.stdout).ok_or_else(|| "GitHub named no version".to_string()),
        false => Err(answer.stderr.trim().to_string()),
    }
}

impl Ide {
    fn updates_file(&self) -> Option<String> {
        self.services.user_dir.as_ref().map(|dir| format!("{dir}/updates.json"))
    }

    fn remembered(&self) -> Remembered {
        let text = self.updates_file().and_then(|file| self.services.fs.read_to_string(&file).ok());
        text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    fn remember(&self, change: impl FnOnce(&mut Remembered)) {
        let mut remembered = self.remembered();
        change(&mut remembered);

        if let Some((file, dir)) = self.updates_file().zip(self.services.user_dir.as_ref()) {
            let json = serde_json::to_string_pretty(&remembered).unwrap_or_default();
            // Not being able to remember it only means looking again.
            let _ = self.services.fs.create_dir_all(dir).and_then(|_| self.services.fs.write(&file, json.as_bytes()));
        }
    }

    pub(crate) fn checks_updates(&self) -> bool {
        self.settings.user.updates.check.unwrap_or(true)
    }

    /// Offers what the last look found, and looks again once a day while
    /// there is a window to say it in.
    pub(crate) fn updates_tick(&mut self) {
        self.drain_update();
        let now = self.services.clock.now_ms();

        if !self.modals.detached || !self.checks_updates() || self.os.updates.inbox.is_some() || now < self.os.updates.next_ms {
            return;
        }

        let remembered = self.remembered();
        self.offer_update(&remembered);
        let due = remembered.checked_ms.saturating_add(DAY_MS);

        // A look from the future means that the clock was changed.
        if now < due && remembered.checked_ms <= now {
            self.os.updates.next_ms = due;
            return;
        }

        self.look_for_update();
    }

    fn look_for_update(&mut self) {
        let (outbox, inbox) = channel();
        let (processes, waker) = (self.services.processes.clone(), self.waker.clone());
        self.os.updates.next_ms = self.services.clock.now_ms() + HOUR_MS;
        self.os.updates.inbox = Some(inbox);
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(latest_version(processes.as_ref()));
            waker();
        }));
    }

    fn offer_update(&mut self, remembered: &Remembered) {
        let newer = remembered.latest.clone().filter(|latest| is_newer(latest, crate::VERSION) && remembered.skipped.as_ref() != Some(latest));

        if newer != self.os.updates.offered {
            self.os.updates.offered = newer;
            self.request_redraw();
        }
    }

    fn drain_update(&mut self) {
        let Some(answer) = self.os.updates.inbox.as_ref().and_then(|inbox| inbox.try_recv().ok()) else {
            return;
        };
        let asked = std::mem::take(&mut self.os.updates.asked);
        self.os.updates.inbox = None;

        let version = match answer {
            Ok(version) => version,
            // Without a network there is nothing to say, unless it was asked for.
            Err(reason) if asked => return self.set_status(format!("Cannot look for updates: {reason}")),
            Err(_) => return,
        };
        let now = self.services.clock.now_ms();
        self.os.updates.next_ms = now + DAY_MS;
        self.remember(|remembered| (remembered.checked_ms, remembered.latest) = (now, Some(version.clone())));
        self.offer_update(&self.remembered());

        match is_newer(&version, crate::VERSION) {
            true => self.set_status(format!("AIDE {version} is available; this is {}", crate::VERSION)),
            false if asked => self.set_status(format!("This is the latest version, {}", crate::VERSION)),
            false => {}
        }
    }

    /// Looks for a newer version now and says what it found. One that was
    /// skipped is offered again.
    pub fn check_for_updates(&mut self) {
        self.remember(|remembered| remembered.skipped = None);
        self.os.updates.asked = true;
        self.set_status("Looking for a newer AIDE\u{2026}");

        if self.os.updates.inbox.is_none() {
            self.look_for_update();
        }
    }

    /// The menu of the notice in the status bar.
    pub(crate) fn open_update_menu(&mut self) {
        let item = |(label, command, separated): (&str, &'static str, bool)| MenuItem {
            label: label.to_string(),
            action: MenuAction::Command(command),
            separated,
            checked: false,
        };
        let items: Vec<MenuItem> = MENU.into_iter().map(item).collect();
        let origin = Point::new((self.size.x - 320.0).max(0.0), (self.size.y - 40.0 - items.len() as f32 * 26.0).max(0.0));
        self.menu = Some(ContextMenu { origin, items, selected: None });
        self.request_redraw();
    }

    /// Opens the page of the offered release, or of the latest one.
    pub(crate) fn open_release(&mut self) {
        let page =
            self.os.updates.offered.as_ref().map_or_else(|| LATEST.to_string(), |version| LATEST.replace("/releases/latest", &format!("{TAG}{version}")));

        if let Err(reason) = self.services.system.open_url(&page) {
            self.set_status(format!("{reason}; the page is {page}"));
        }
    }

    pub(crate) fn copy_install_command(&mut self) {
        self.services.clipboard.set(INSTALL);
        self.set_status("Copied: close AIDE and run the command in a terminal to install the latest version");
    }

    pub(crate) fn skip_update(&mut self) {
        let Some(version) = self.os.updates.offered.take() else {
            return self.set_status("No update is offered");
        };
        self.set_status(format!("AIDE {version} is not offered again; Check for Updates does"));
        self.remember(|remembered| remembered.skipped = Some(version));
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

    fn answer(version: &str) -> String {
        format!("HTTP/1.1 302 Found\r\nServer: x\r\nLocation: https://github.com/comfortablynumb/aide/releases/tag/v{version}\r\n\r\n")
    }

    fn ide(version: &str) -> (Ide, Arc<MockProcessHost>, Arc<ManualClock>) {
        let host = Arc::new(MockProcessHost::new().on("curl", MockRun::ok(&answer(version))));
        let clock = Arc::new(ManualClock::default());
        clock.advance_ms(DAY_MS * 3);
        let mut services = test_services_with(MemoryFs::new(), MockProcessHost::new());
        (services.processes, services.clock) = (host.clone(), clock.clone());
        let mut ide = Ide::new(services);
        ide.modals.detached = true;
        (ide, host, clock)
    }

    fn offered(ide: &mut Ide) -> Option<String> {
        ide.updates_tick();
        ide.updates_tick();
        ide.os.updates.offered.clone()
    }

    #[test]
    fn versions_are_numbers_and_nothing_else() {
        assert!(is_newer("0.10.0", "0.9.9") && is_newer("1.0.0", "0.99.0") && !is_newer("0.9.9", "0.9.9"));
        assert_eq!(version_in(&answer("1.2.3")).as_deref(), Some("1.2.3"));
        assert_eq!(version_in(&answer("1.2.3/../x")), None);
        assert_eq!(version_in("HTTP/1.1 200 OK\r\n"), None);
    }

    #[test]
    fn a_newer_version_is_offered_after_one_look_a_day() {
        let (mut ide, host, clock) = ide("99.0.0");
        assert_eq!(offered(&mut ide).as_deref(), Some("99.0.0"));
        clock.advance_ms(DAY_MS / 2);
        offered(&mut ide);
        ide.os.updates.next_ms = 0;
        offered(&mut ide);
        assert_eq!(host.displayed_runs().len(), 1, "another window does not look again either");
        clock.advance_ms(DAY_MS / 2);
        offered(&mut ide);
        assert_eq!(host.displayed_runs().len(), 2);
        ide.skip_update();
        ide.os.updates.next_ms = 0;
        assert_eq!(offered(&mut ide), None);
        ide.check_for_updates();
        assert_eq!(offered(&mut ide).as_deref(), Some("99.0.0"), "asking brings a skipped one back");
    }

    #[test]
    fn nobody_looks_without_a_window_or_when_it_is_turned_off() {
        let (mut ide, host, _) = ide("99.0.0");
        ide.modals.detached = false;
        assert_eq!(offered(&mut ide), None);
        ide.modals.detached = true;
        ide.change_pref(crate::prefs::Pref::CheckUpdates, true).unwrap();
        assert_eq!((offered(&mut ide), host.displayed_runs().len()), (None, 0));
    }

    #[test]
    fn asking_always_gets_an_answer() {
        let (mut ide, ..) = ide("0.0.1");
        ide.check_for_updates();
        assert_eq!(offered(&mut ide), None);
        assert!(ide.status.starts_with("This is the latest version"));
        ide.services.processes = Arc::new(MockProcessHost::new().on("curl", MockRun::failing("no network", 6)));
        ide.check_for_updates();
        offered(&mut ide);
        assert_eq!(ide.status, "Cannot look for updates: no network");
    }
}
