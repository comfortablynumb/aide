use super::{AgentNews, News, Place};
use crate::ide::Ide;
use crate::services::{test_services_with, ManualClock, TestSystem};
use crate::term_session::TermPlace;
use aide_process::{MockProcessHost, MockRun};
use aide_ui::{InputEvent, Key, KeyPress, Modifiers};
use aide_workspace::MemoryFs;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;

struct Desk {
    ide: Ide,
    system: Arc<TestSystem>,
    clock: Arc<ManualClock>,
}

/// The folder `/home/shop` with the agent Claude.
fn desk(command: &str) -> Desk {
    let (system, clock) = (Arc::new(TestSystem::default()), Arc::new(ManualClock::default()));
    let settings = format!("[terminal]\nprogram = [\"zsh\"]\n[agent]\n{command}\n");
    let fs = MemoryFs::new().with_file("/home/shop/a.txt", "one\n").with_file("/home/shop/.aide/settings.toml", &settings);
    let host = MockProcessHost::new().installed("claude").on("claude", MockRun::ok("")).on("/usr/bin/claude", MockRun::ok("")).on("zsh", MockRun::ok(""));
    let mut services = test_services_with(fs, host);
    (services.system, services.clock) = (system.clone(), clock.clone());
    let mut ide = Ide::new(services);
    ide.open_folder("/home/shop").unwrap();
    ide.open_file("/home/shop/a.txt").unwrap();
    Desk { ide, system, clock }
}

impl Desk {
    /// An agent that was given something to do through the protocol.
    fn asked() -> Self {
        let mut desk = desk("command = [\"claude\", \"acp\"]");
        desk.ide.agent_prompt("fix it").unwrap();
        desk.ide.agent_message(&json!({ "id": 1, "result": { "protocolVersion": 1 } }));
        desk.ide.agent_message(&json!({ "id": 2, "result": { "sessionId": "s" } }));
        desk
    }

    fn asks_to_run(&mut self, id: u64, what: &str) {
        let params = json!({ "toolCall": { "title": what }, "options": [{ "optionId": "y", "name": "Allow", "kind": "allow_once" }] });
        self.ide.agent_message(&json!({ "id": id, "method": "session/request_permission", "params": params }));
    }

    fn ends_turn(&mut self, answer: Value) {
        self.ide.agent_message(&json!({ "id": 3, "result": answer }));
    }

    /// The user goes to another program, or comes back.
    fn in_front(&mut self, focused: bool) {
        self.ide.handle_input(InputEvent::Focus(focused));
    }

    /// The notifications shown, each in a line.
    fn told(&self) -> Vec<String> {
        self.system.notified.lock().unwrap().iter().map(|(News { title, text }, _)| format!("{title} | {text}")).collect()
    }

    fn click_last(&mut self) {
        let opened = self.system.notified.lock().unwrap().last().expect("a notification").1.clone();
        opened();
        self.ide.tick();
    }

    /// The program in the agent's terminal writes `text` every 100 ms.
    fn works(&mut self, times: usize, text: &str) {
        for _ in 0..times {
            self.clock.advance_ms(100);
            self.ide.agent.term.session.as_mut().unwrap().feed(text.as_bytes());
            self.ide.watch_agent_terminal(true);
        }
    }

    fn silent(&mut self, ms: u64) {
        self.clock.advance_ms(ms);
        self.ide.watch_agent_terminal(false);
    }
}

#[test]
fn an_agent_calls_the_user_who_is_in_another_program() {
    let mut desk = Desk::asked();
    desk.in_front(false);
    desk.asks_to_run(50, "Run cargo test");
    assert_eq!(desk.told(), ["Claude needs your answer | shop: Run cargo test"]);
    assert!(desk.ide.calls_the_user(), "the window is marked");
    desk.asks_to_run(51, "Run cargo bench");
    assert_eq!(desk.told().len(), 1, "the user was told and did not come yet");
    desk.in_front(true);
    assert!(!desk.ide.calls_the_user());
    assert_eq!(desk.system.withdrawn.load(Ordering::Relaxed), 1, "the notification goes when the user is back");
    desk.in_front(false);
    desk.ends_turn(json!({ "stopReason": "end_turn" }));
    assert_eq!(desk.told()[1], "Claude is done | shop");
}

#[test]
fn errors_are_told_and_what_the_user_cancelled_is_not() {
    let mut desk = Desk::asked();
    desk.in_front(false);
    desk.ends_turn(json!({ "stopReason": "cancelled" }));
    assert!(desk.told().is_empty());
    let mut desk = Desk::asked();
    desk.in_front(false);
    desk.ends_turn(json!({ "stopReason": "max_tokens" }));
    assert_eq!(desk.told(), ["Claude stopped with an error | shop: Turn ended: max_tokens"]);
}

#[test]
fn in_front_the_tab_of_the_agent_tells_it() {
    let mut desk = Desk::asked();
    desk.ends_turn(json!({ "stopReason": "end_turn" }));
    assert!(desk.told().is_empty() && !desk.ide.calls_the_user());
    assert!(desk.ide.agent.page.wants_attention);
    assert_eq!(desk.ide.status, "Claude is done: open the Agent tab");
    let mut desk = Desk::asked();
    desk.ide.show_agent_page();
    desk.ide.status.clear();
    desk.ends_turn(json!({ "stopReason": "end_turn" }));
    assert!(!desk.ide.agent.page.wants_attention && desk.ide.status.is_empty(), "the user is looking at it");
}

#[test]
fn a_click_leads_to_the_agent_that_called() {
    let mut desk = Desk::asked();
    desk.system.windows.lock().unwrap().push(1);
    desk.ide.open_preferences();
    desk.in_front(false);
    desk.ends_turn(json!({ "stopReason": "end_turn" }));
    assert!(!desk.ide.agent.page.shown);
    desk.click_last();
    assert_eq!(*desk.system.shown.lock().unwrap(), [1], "the window of this process");
    assert!(desk.ide.agent.page.shown && !desk.ide.agent.page.wants_attention && !desk.ide.calls_the_user());
    assert_eq!(desk.system.withdrawn.load(Ordering::Relaxed), 1);
    desk.ide.hide_agent_page();
    desk.ide.tick();
    assert!(!desk.ide.agent.page.shown, "one click counts once");
}

#[test]
fn nothing_is_shown_when_the_user_does_not_want_it() {
    let mut desk = Desk::asked();
    desk.ide.change_pref(crate::prefs::Pref::Notifications, true).unwrap();
    assert!(desk.ide.services.fs.read_to_string("/user/settings.toml").unwrap().contains("[notifications]\nenabled = false"));
    desk.in_front(false);
    desk.ends_turn(json!({ "stopReason": "end_turn" }));
    assert!(desk.told().is_empty() && !desk.ide.calls_the_user());
}

#[test]
fn the_program_of_an_agent_calls_when_it_falls_silent() {
    let mut desk = desk("command = [\"claude\"]\nterminal = true");
    desk.ide.start_agent().unwrap();
    desk.works(5, "Welcome\r\n");
    desk.in_front(false);
    desk.silent(10_000);
    assert!(desk.told().is_empty(), "it has only drawn its first screen");
    desk.in_front(true);

    for text in ["f", "i", "x"] {
        desk.ide.term_key(TermPlace::Agent, &KeyPress { key: Key::Char('f'), modifiers: Modifiers::NONE, text: Some(text.to_string()) });
        desk.works(6, text);
    }

    desk.in_front(false);
    desk.silent(10_000);
    assert!(desk.told().is_empty(), "the user was typing and went to look something up");
    desk.in_front(true);
    desk.ide.term_key(TermPlace::Agent, &KeyPress { key: Key::Enter, modifiers: Modifiers::NONE, text: None });
    desk.in_front(false);
    desk.works(20, "\r\u{2732} Thinking");
    assert_eq!(desk.ide.news_wait(), Some(4_000));
    desk.silent(3_900);
    assert!(desk.told().is_empty());
    desk.silent(100);
    assert_eq!(desk.told(), ["Claude is done or waits for you | shop"]);
    assert_eq!(desk.ide.news_wait(), None);
}

#[test]
fn what_the_program_of_an_agent_says_is_told_at_once() {
    let mut desk = desk("command = [\"claude\"]\nterminal = true");
    desk.ide.start_agent().unwrap();
    desk.ide.send_term(TermPlace::Agent, "fix it\r").unwrap();
    desk.in_front(false);
    desk.works(20, "\r\u{2732} Thinking");
    desk.works(1, "\x1b]777;notify;Claude Code;Claude needs your permission to use Bash\x07");
    assert_eq!(desk.told(), ["Claude calls you | shop: Claude needs your permission to use Bash"]);
    desk.silent(9_000);
    assert_eq!(desk.told().len(), 1, "its silence says no more");
    desk.in_front(true);
    desk.in_front(false);
    desk.works(1, "\x07");
    assert_eq!(desk.told()[1], "Claude is done or waits for you | shop");
}

#[test]
fn the_end_of_a_program_is_news_too() {
    let mut desk = desk("command = [\"claude\"]\nterminal = true");
    desk.ide.start_agent().unwrap();
    desk.in_front(false);
    desk.ide.tick();
    assert_eq!(desk.told(), ["Claude has ended | shop"]);
    desk.clock.advance_ms(60_000);
    desk.ide.tick();
    assert_eq!((desk.told().len(), desk.ide.news_wait()), (1, None));
}

#[test]
fn a_program_in_a_terminal_tab_calls_and_a_click_shows_its_tab() {
    let mut desk = desk("");
    desk.ide.open_shell(None).unwrap();
    desk.clock.advance_ms(500);
    desk.ide.open_shell(None).unwrap();
    desk.in_front(false);
    desk.ide.terminal.tabs.sessions[0].feed(b"\x1b]9;The backup is ready\x07");
    desk.ide.take_shell_calls();
    assert_eq!(desk.told(), ["zsh calls you | shop: The backup is ready"]);
    desk.ide.dock.toggle("terminal");
    desk.click_last();
    assert!(desk.ide.dock.is_visible("terminal"));
    assert_eq!(desk.ide.terminal.tabs.current, Some(0), "the tab it runs in, not the last one");
}

#[test]
fn news_that_were_not_seen_are_kept_with_the_next() {
    let mut desk = desk("command = [\"claude\"]\nterminal = true");
    desk.in_front(false);
    let passed = || News { title: "CI passed on main".into(), text: String::new() };
    desk.ide.agent_news(AgentNews::Asks("Run it?".into()));
    desk.ide.tell(Place::GitHub, passed());
    desk.ide.tell(Place::GitHub, passed());
    desk.ide.agent_news(AgentNews::Done);
    assert_eq!(
        desk.told(),
        [
            "Claude needs your answer | shop: Run it?",
            "CI passed on main | shop\nEarlier: Claude needs your answer",
            "Claude is done | shop\nEarlier: CI passed on main",
        ]
    );
}
