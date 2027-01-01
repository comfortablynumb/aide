//! Profiling: runs a configuration while its functions are measured, and
//! shows where the time went on a page of its own (`page.rs`).

mod page;

pub(crate) use page::{millis, placed, FRAME};
pub use page::{ProfileView, Profiled};

use crate::ide::Ide;
use crate::run::ExitInfo;
use aide_profile::{plan, Plan, Profile};
use aide_runner::{Action, RunConfig};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

struct Measured {
    number: u64,
    profile: Result<Profile, String>,
}

/// A run being measured.
struct Running {
    number: u64,
    name: String,
    plan: Arc<Plan>,
    /// Whether the program itself was reached, after its build.
    started: Arc<AtomicBool>,
}

pub struct ProfileState {
    pub(crate) page: page::ProfilePage,
    running: Option<Running>,
    /// What was measured last, to do it again.
    last_config: Option<RunConfig>,
    /// Counts the runs; tools wait for `done` to reach theirs.
    pub runs: u64,
    pub done: u64,
    /// What went wrong the last time.
    pub error: Option<String>,
    inbox: Receiver<Measured>,
    outbox: Sender<Measured>,
}

impl Default for ProfileState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { page: Default::default(), running: None, last_config: None, runs: 0, done: 0, error: None, inbox, outbox }
    }
}

impl Ide {
    /// Runs the selected configuration, or the one called `name`, and
    /// measures where its time goes.
    pub fn start_profile(&mut self, name: Option<&str>) -> Result<(), String> {
        let chosen = match name {
            Some(name) => Some(self.run.config(name).ok_or_else(|| self.no_config(format!("no run configuration `{name}`")))?),
            None => self.run.current().filter(|config| config.action == Action::Run),
        };
        let config = chosen.cloned().or_else(|| self.preferred(Action::Run));
        let config = config
            .or_else(|| crate::commands::current_file_config(self).ok())
            .ok_or_else(|| self.no_config("there is no configuration that runs a program"))?;
        self.profile_config(config)
    }

    /// Measures again what was measured last.
    pub fn profile_again(&mut self) -> Result<(), String> {
        let config = self.profile.last_config.clone().ok_or("nothing was profiled yet")?;
        self.profile_config(config)
    }

    pub(crate) fn profile_config(&mut self, config: RunConfig) -> Result<(), String> {
        // The overlay of a Go build is made from the files on disk.
        crate::commands::save_all_tabs(self).map_err(|error| error.to_string())?;
        let made = plan(&config, self.services.system.profile_method(), self.services.fs.as_ref())?;
        let (made, started) = (Arc::new(made), Arc::new(AtomicBool::new(false)));
        self.profile.runs += 1;
        let number = self.profile.runs;
        let begins = self.when_it_begins(made.clone(), (number, started.clone()));
        self.start_watched(made.config.clone(), Some(begins));
        self.profile.running = Some(Running { number, name: config.name.clone(), plan: made, started });
        self.profile.last_config = Some(config);
        self.profile.error = None;
        self.set_status("Profiling; the page opens when the program ends or is stopped");
        Ok(())
    }

    /// What is done when the program starts: some profilers look at it
    /// from outside while it runs.
    fn when_it_begins(&self, plan: Arc<Plan>, (number, started): (u64, Arc<AtomicBool>)) -> aide_runner::OnProgram {
        let (host, fs, system) = (self.services.processes.clone(), self.services.fs.clone(), self.services.system.clone());
        let (outbox, waker, background) = (self.profile.outbox.clone(), self.waker.clone(), self.services.background.clone());
        Box::new(move |pid| {
            started.store(true, Ordering::SeqCst);

            if plan.watches() {
                background.spawn(Box::new(move || {
                    let own = system.sampler();
                    let profile = plan.watch(pid, (host.as_ref(), fs.as_ref(), own.as_deref()));
                    let _ = outbox.send(Measured { number, profile });
                    waker();
                }));
            }
        })
    }

    /// The program ended: other profilers wrote what they saw to files.
    pub(crate) fn profile_after_run(&mut self, exit: ExitInfo) {
        let Some(running) = &self.profile.running else {
            return;
        };

        if !running.started.load(Ordering::SeqCst) {
            let reason = if exit.stopped { "it was stopped before the program started" } else { "the program could not be built or started" };
            return self.profile_failed(reason);
        }

        if running.plan.watches() {
            return;
        }

        let (number, plan) = (running.number, running.plan.clone());
        let (host, fs) = (self.services.processes.clone(), self.services.fs.clone());
        let (outbox, waker) = (self.profile.outbox.clone(), self.waker.clone());
        self.set_status("Reading the profile\u{2026}");
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(Measured { number, profile: plan.collect(host.as_ref(), fs.as_ref()) });
            waker();
        }));
    }

    fn profile_failed(&mut self, reason: &str) {
        self.profile.running = None;
        self.profile.done = self.profile.runs;
        self.set_status(format!("No profile: {reason}"));
        self.profile.error = Some(reason.to_string());
    }

    /// Forgets the run being measured, whose program another run replaces.
    pub(crate) fn abandon_profile(&mut self) {
        if self.profile.running.is_some() {
            self.profile_failed("another run took its place");
        }
    }

    pub(crate) fn drain_profiles(&mut self) {
        while let Ok(measured) = self.profile.inbox.try_recv() {
            let Some(running) = self.profile.running.take_if(|running| running.number == measured.number) else {
                continue;
            };

            match measured.profile {
                Ok(profile) => {
                    self.profile.done = self.profile.runs;
                    self.show_profile(Profiled::new(running.name, profile, self.workspace.as_ref().map(|workspace| workspace.root.as_str())));
                }
                Err(error) => self.profile_failed(&error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services_with, TestSystem};
    use aide_process::{CommandSpec, MockProcessHost, MockRun};
    use aide_profile::{Function, Recorder, Sampler};
    use aide_runner::Toolchain;
    use aide_workspace::MemoryFs;

    pub(super) fn profile() -> Profile {
        let [start, main, work, step] = ["rt::start", "main", "work", "lib::step"].map(Function::new);
        let (main, work) = (main.at("/w/src/main.rs", 3), work.at("/w/src/main.rs", 1));
        let mut recorder = Recorder::new("All");
        recorder.add([&start, &main, &work, &step], 60_000);
        recorder.add([&start, &main, &work], 30_000);
        recorder.add([&start, &main, &step], 10_000);
        recorder.finish().unwrap()
    }

    struct Fixed;

    impl Sampler for Fixed {
        fn watch(&self, pid: u32) -> Result<Profile, String> {
            assert!(pid > 0);
            Ok(profile())
        }
    }

    pub(super) fn ide(config: RunConfig, host: MockProcessHost) -> Ide {
        let main = "package main\n\nfunc main() {}\n";
        let fs = MemoryFs::new().with_file("/w/src/main.rs", "fn work() {}\n\nfn main() {}\n").with_file("/w/main.go", main);
        let mut services = test_services_with(fs, host);
        services.system = Arc::new(TestSystem { sampler: Some(|| Box::new(Fixed)), ..TestSystem::default() });
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.tick();
        ide.run.configs = vec![config];
        ide
    }

    pub(super) fn config(steps: &[&[&str]]) -> RunConfig {
        let mut config = RunConfig::new("app", Action::Run, Toolchain::Custom);
        config.steps = steps.iter().map(|step| CommandSpec::new(step[0]).args(step[1..].iter().copied()).cwd("/w")).collect();
        config
    }

    pub(super) fn settle(ide: &mut Ide) {
        for _ in 0..2000 {
            ide.tick();

            if ide.profile.running.is_none() {
                return;
            }

            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        panic!("the profile never came");
    }

    #[test]
    fn a_program_is_watched_while_it_runs() {
        let mut ide = ide(config(&[&["/w/app"]]), MockProcessHost::new().on("/w/app", MockRun::ok("done")));
        ide.start_profile(None).unwrap();
        settle(&mut ide);
        let page = &ide.profile.page;
        assert!(page.shown && page.profiled.as_ref().unwrap().profile.total() == 100_000, "{}", ide.status);
        assert_eq!((ide.profile.done, ide.profile.error.as_deref()), (1, None));
        ide.profile_again().unwrap();
        settle(&mut ide);
        assert_eq!(ide.profile.done, 2);
        assert!(ide.start_profile(Some("other")).is_err());
    }

    #[test]
    fn a_build_that_fails_leaves_no_profile() {
        let host = MockProcessHost::new().on("make", MockRun::failing("error", 1));
        let mut ide = ide(config(&[&["make"], &["/w/app"]]), host);
        ide.start_profile(None).unwrap();
        settle(&mut ide);
        assert!(!ide.profile.page.shown && ide.profile.error.as_deref().unwrap().contains("could not be built"));
    }

    #[test]
    fn a_go_program_is_asked_after_it_ended() {
        let raw = "Samples:\nx\n 1 5000000: 1\nLocations\n 1: 0x1 M=1 main.main /w/main.go:3:0 s=3\nMappings\n";
        let host = MockProcessHost::new().on("go build", MockRun::ok("")).on("/w/app", MockRun::ok("")).on("go tool pprof", MockRun::ok(raw));
        let mut ide = ide(config(&[&["go", "build", "-o", "/w/app", "."], &["/w/app"]]), host);
        // The program of the test writes no file.
        let fs = ide.services.fs.clone();
        ide.start_profile(None).unwrap();
        fs.write("/w/.aide/profile/000.pprof", b"x").unwrap();
        settle(&mut ide);
        assert_eq!(ide.profile.page.profiled.as_ref().unwrap().profile.total(), 5000);
    }
}
