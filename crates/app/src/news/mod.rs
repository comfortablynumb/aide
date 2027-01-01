//! What happens while the user is in another program: an agent is done or
//! needs an answer, the checks of a push have ended, a program in a
//! terminal calls. The system shows it as a notification and marks the
//! window; a click leads to the place it is about.

#[cfg(all(unix, not(target_os = "macos")))]
#[path = "linux.rs"]
pub(crate) mod platform;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
pub(crate) mod platform;
#[cfg(windows)]
#[path = "win.rs"]
pub(crate) mod platform;
#[cfg(test)]
mod tests;
mod watch;

pub(crate) use watch::Watch;

use crate::ide::Ide;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// What a notification says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    pub title: String,
    pub text: String,
}

/// Called, from any thread, when the user clicks a notification.
pub type Opened = Arc<dyn Fn() + Send + Sync>;

/// What news are about, and where they are looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// The agent of this number.
    Agent(usize),
    /// The terminal tab whose program was started at this time.
    Terminal(u64),
    /// The checks of the branch.
    GitHub,
}

/// What an agent has to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AgentNews {
    Done,
    /// It waits for an answer to this.
    Asks(String),
    Failed(String),
    /// Its program in a terminal fell silent: it is done, or it asks.
    Silent,
    /// Its program in a terminal sent a message.
    Says(String),
    /// Its program in a terminal has ended.
    Ended,
}

impl AgentNews {
    /// The news in a line, and what goes under it.
    fn of(self, name: &str) -> (String, String) {
        match self {
            AgentNews::Done => (format!("{name} is done"), String::new()),
            AgentNews::Asks(what) => (format!("{name} needs your answer"), what),
            AgentNews::Failed(error) => (format!("{name} stopped with an error"), error),
            AgentNews::Silent => (format!("{name} is done or waits for you"), String::new()),
            AgentNews::Says(text) => (format!("{name} calls you"), text),
            AgentNews::Ended => (format!("{name} has ended"), String::new()),
        }
    }
}

/// What the user was told and has not seen yet.
#[derive(Default)]
pub(crate) struct NewsState {
    /// Told since the user left, the newest last.
    unseen: Vec<(Place, String)>,
    /// What the notification shown last is about.
    newest: Option<Place>,
    /// That notification was clicked.
    opened: Arc<AtomicBool>,
}

impl NewsState {
    /// Notes `title`; false when the user was told the same before.
    fn add(&mut self, place: Place, title: &str) -> bool {
        if self.unseen.iter().any(|(at, told)| *at == place && told == title) {
            return false;
        }

        self.unseen.retain(|(at, _)| *at != place);
        self.unseen.push((place, title.to_string()));
        self.newest = Some(place);
        true
    }

    /// The other news that are still unseen, in a line.
    fn earlier(&self) -> Option<String> {
        let (_, earlier) = self.unseen.split_last()?;
        let titles: Vec<&str> = earlier.iter().rev().map(|(_, title)| title.as_str()).collect();
        (!titles.is_empty()).then(|| format!("Earlier: {}", titles.join(", ")))
    }
}

impl Ide {
    fn notifies(&self) -> bool {
        self.settings.user.notifications.enabled.unwrap_or(true)
    }

    /// Whether the window is to draw attention while it is not in front.
    pub(crate) fn calls_the_user(&self) -> bool {
        !self.os.news.unseen.is_empty()
    }

    /// Tells the user something when another program is in front.
    pub(crate) fn tell(&mut self, place: Place, news: News) {
        if !self.os.tree_watch.is_away() || !self.notifies() || !self.os.news.add(place, &news.title) {
            return;
        }

        let project = self.workspace.as_ref().map(|workspace| aide_workspace::file_name_of(&workspace.root).to_string());
        let first = project.into_iter().chain(Some(news.text).filter(|text| !text.is_empty())).collect::<Vec<_>>().join(": ");
        let text = std::iter::once(first).chain(self.os.news.earlier()).collect::<Vec<_>>().join("\n");
        let (opened, waker) = (self.os.news.opened.clone(), self.waker.clone());
        let clicked = move || {
            opened.store(true, Ordering::Release);
            waker();
        };
        self.services.system.notify(&News { title: news.title, text }, Arc::new(clicked));
    }

    /// The user is back in the window.
    pub(crate) fn news_seen(&mut self) {
        if !self.os.news.unseen.is_empty() {
            self.os.news.unseen.clear();
            self.services.system.withdraw_news();
        }
    }

    /// Shows what a notification was about once it was clicked.
    pub(crate) fn news_tick(&mut self) {
        if !self.os.news.opened.swap(false, Ordering::AcqRel) {
            return;
        }

        self.services.system.show_window(self.services.system.pid());
        self.news_seen();

        match self.os.news.newest.take() {
            Some(Place::Agent(number)) => {
                let found = self.switch_agent(number);
                self.close_popup();
                self.show_agent_page();
                self.status_of(found);
            }
            Some(Place::Terminal(started)) => self.show_terminal_of(started),
            Some(Place::GitHub) => {
                self.close_popup();
                self.show_github();
            }
            None => {}
        }
    }

    fn show_terminal_of(&mut self, started: u64) {
        let tab = self.terminal.tabs.sessions.iter().position(|session| session.started_ms == started);
        self.close_popup();
        self.dock.show("terminal");
        self.select_shell_tab(tab.or(self.terminal.tabs.current));
    }

    /// The agent has news: marks its tab when the page is not in view,
    /// and tells the user when another program is in front. The keyboard
    /// stays where it is, so that what is being typed elsewhere cannot
    /// answer the agent by accident.
    pub(crate) fn agent_news(&mut self, news: AgentNews) {
        let (agent, branch) = (self.agent_name(), self.agent.home.as_ref().map(|home| home.branch.clone()));
        let name = branch.map_or(agent.clone(), |branch| format!("{agent} ({branch})"));
        let (title, text) = news.of(&name);

        if !self.agent.page.shown {
            self.agent_wants_attention();
            self.set_status(format!("{title}: open the Agent tab"));
        }

        self.tell(Place::Agent(self.agent.number), News { title, text });
    }

    /// Looks at the program in the agent's terminal, which just `wrote`
    /// something or did not: whether it called the user, stopped working
    /// or has ended.
    pub(crate) fn watch_agent_terminal(&mut self, wrote: bool) {
        let now = self.services.clock.now_ms();
        let term = &mut self.agent.term;
        let Some(session) = term.session.as_mut() else {
            return;
        };

        if std::mem::take(&mut session.sent_line) {
            term.watch.asked();
        }

        if wrote {
            term.watch.wrote(now, session.typed_ms);
        }

        let ended = wrote && !session.is_running();
        let call = session.screen.take_call();

        if ended || call.is_some() {
            term.watch.called();
        }

        let news = match call {
            _ if ended => Some(AgentNews::Ended),
            Some(text) if !text.is_empty() => Some(AgentNews::Says(text)),
            Some(_) => Some(AgentNews::Silent),
            None => term.watch.has_stopped(now).then_some(AgentNews::Silent),
        };

        if let Some(news) = news {
            self.agent_news(news);
        }
    }

    /// How long until it can be said that an agent at work has stopped.
    pub(crate) fn news_wait(&self) -> Option<u64> {
        let now = self.services.clock.now_ms();
        self.agents().filter(|agent| agent.term.session.is_some()).filter_map(|agent| agent.term.watch.wait(now)).min()
    }

    /// Tells about programs in the Terminal window that called the user.
    pub(crate) fn take_shell_calls(&mut self) {
        let titles = self.terminal.tabs.titles();
        let sessions = self.terminal.tabs.sessions.iter_mut().zip(titles);
        let calls: Vec<_> = sessions.filter_map(|(session, title)| Some((session.started_ms, title, session.screen.take_call()?))).collect();

        for (started, title, text) in calls {
            self.tell(Place::Terminal(started), News { title: format!("{title} calls you"), text });
        }
    }
}
