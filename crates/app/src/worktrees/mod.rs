//! Several agents at once: the one of the project folder, and others that
//! each work in a git worktree, a folder with a branch of its own. One of
//! them is in front, in [`Ide::agent`]; the others go on behind it.

mod actions;
mod git;
#[cfg(test)]
mod tests;

use crate::agent::AgentState;
use crate::ide::Ide;
use aide_vcs::StatusEntry;
use std::sync::mpsc::{channel, Receiver, Sender};

/// Where an agent works when that is not the project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    /// Top folder of the worktree.
    pub top: String,
    /// The folder in it that stands for the project folder.
    pub folder: String,
    pub branch: String,
}

/// What git did in the background.
enum Answer {
    Made(Result<Home, String>),
    /// The worktree that was removed, and what became of its branch.
    Removed(Home, Result<String, String>),
}

pub struct Crew {
    /// The agents that are not in front.
    parked: Vec<AgentState>,
    /// Names the next one.
    next: usize,
    /// An agent that is not in front has the place of the one that is.
    visiting: bool,
    /// Git makes or removes a worktree.
    pub busy: bool,
    /// Worktrees made or removed; tools wait for it to change.
    pub done: u64,
    pub error: Option<String>,
    inbox: Receiver<Answer>,
    outbox: Sender<Answer>,
}

impl Default for Crew {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { parked: Vec::new(), next: 1, visiting: false, busy: false, done: 0, error: None, inbox, outbox }
    }
}

/// An agent as the row over the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Names it; 0 is the agent of the project folder.
    pub number: usize,
    pub label: String,
    pub folder: Option<String>,
    pub in_front: bool,
    pub running: bool,
    pub busy: bool,
    pub wants_attention: bool,
    /// Files it changed that were not looked at.
    pub changed: usize,
}

fn member(agent: &AgentState, in_front: bool) -> Member {
    Member {
        number: agent.number,
        label: agent.home.as_ref().map_or_else(|| "Project folder".to_string(), |home| home.branch.clone()),
        folder: agent.home.as_ref().map(|home| home.folder.clone()),
        in_front,
        running: agent.is_running(),
        busy: agent.is_busy(),
        wants_attention: agent.page.wants_attention,
        changed: agent.changes.len(),
    }
}

impl Ide {
    /// Every agent, the one of the project folder first.
    pub fn crew(&self) -> Vec<Member> {
        let mut crew: Vec<Member> = self.vcs.crew.parked.iter().map(|agent| member(agent, false)).collect();
        crew.push(member(&self.agent, true));
        crew.sort_by_key(|member| member.number);
        crew
    }

    /// The agent in front and the others.
    pub(crate) fn agents(&self) -> impl Iterator<Item = &AgentState> {
        std::iter::once(&self.agent).chain(&self.vcs.crew.parked)
    }

    pub(crate) fn agents_mut(&mut self) -> impl Iterator<Item = &mut AgentState> {
        std::iter::once(&mut self.agent).chain(&mut self.vcs.crew.parked)
    }

    /// Does `work` for every agent, each being the one in front meanwhile.
    pub(crate) fn for_each_agent(&mut self, work: impl Fn(&mut Ide)) {
        work(self);

        for index in 0..self.vcs.crew.parked.len() {
            std::mem::swap(&mut self.agent, &mut self.vcs.crew.parked[index]);
            self.vcs.crew.visiting = true;
            work(self);
            self.vcs.crew.visiting = false;
            std::mem::swap(&mut self.agent, &mut self.vcs.crew.parked[index]);
        }
    }

    /// Takes what the agents said and did.
    pub(crate) fn drain_agents(&mut self) {
        self.for_each_agent(|ide| {
            ide.drain_agent_events();
            ide.drain_agent_terminal();
            ide.drain_agent_changes();
        });
        self.drain_worktrees();
    }

    /// Whether [`Ide::agent`] is the one the user sees.
    pub(crate) fn agent_is_in_front(&self) -> bool {
        !self.vcs.crew.visiting
    }

    /// The folder the agent works in.
    pub(crate) fn agent_home(&self) -> Option<String> {
        let own = self.agent.home.as_ref().map(|home| home.folder.clone());
        own.or_else(|| self.workspace.as_ref().map(|workspace| workspace.root.clone()))
    }

    /// Normalized `path` if it lies inside the folder of the agent, which
    /// may only change files there.
    pub(crate) fn agent_path(&self, path: &str) -> Result<String, String> {
        let Some(home) = &self.agent.home else {
            return self.workspace_path(path);
        };
        let path = self.services.fs.absolute(path);

        match path.strip_prefix(home.folder.as_str()).is_some_and(|rest| rest.starts_with('/')) {
            true => Ok(path),
            false => Err(format!("{path} is outside the agent's worktree {}", home.folder)),
        }
    }

    /// Brings `agent` to the front, in the place of the one that is.
    fn bring_forward(&mut self, mut agent: AgentState) {
        let page = &mut self.agent.page;
        (agent.page.shown, agent.page.rects) = (page.shown, page.rects);
        agent.page.wants_attention &= !page.shown;
        page.shown = false;
        self.vcs.crew.parked.push(std::mem::replace(&mut self.agent, agent));
        self.seen_another_agent();
    }

    /// The list of changes in the Git window is that of the agent in front.
    fn seen_another_agent(&mut self) {
        self.vcs.ui.stale = true;

        if self.vcs.ui.tab == crate::git::GitTab::Agent {
            self.keep_git_selection();
        }

        if self.agent.page.shown {
            self.show_agent_page();
        }

        self.request_redraw();
    }

    /// Shows another agent on the Agent page.
    pub fn switch_agent(&mut self, number: usize) -> Result<(), String> {
        if self.agent.number == number {
            return Ok(());
        }

        let index = self.vcs.crew.parked.iter().position(|agent| agent.number == number).ok_or("there is no such agent")?;
        let agent = self.vcs.crew.parked.remove(index);
        self.bring_forward(agent);
        Ok(())
    }

    /// Goes to the next agent, after the last one to the first.
    pub fn next_agent(&mut self) -> Result<(), String> {
        let crew = self.crew();
        let at = crew.iter().position(|member| member.in_front).unwrap_or(0);
        self.show_agent_page();
        self.switch_agent(crew[(at + 1) % crew.len()].number)
    }

    /// An agent for `home`, started when one was chosen.
    fn join_agent(&mut self, home: Home) -> Result<(), String> {
        self.show_agent_page();

        let there = self.agents().find(|agent| agent.home.as_ref().is_some_and(|own| own.top == home.top)).map(|agent| agent.number);

        if let Some(number) = there {
            return self.switch_agent(number);
        }

        // The IDE's own tools work on the project folder: they are not
        // offered to an agent that is to stay in its worktree.
        let mut agent = AgentState::default();
        (agent.number, agent.chosen, agent.home) = (self.vcs.crew.next, self.agent.chosen.clone(), Some(home));
        self.vcs.crew.next += 1;
        self.bring_forward(agent);

        if self.agent_run().is_some() {
            self.start_agent()
        } else {
            Ok(())
        }
    }

    /// What the tooltip of an agent in the row says.
    pub(crate) fn member_tip(&self, number: usize) -> Option<String> {
        let member = self.crew().into_iter().find(|member| member.number == number)?;
        Some(match member.folder {
            Some(folder) => format!("Agent on the branch {}\nWorks in {folder}", member.label),
            None => "Agent of the project folder".to_string(),
        })
    }

    /// Stops the agent in front and takes it off the row; its worktree
    /// stays on disk.
    pub fn close_worktree(&mut self) -> Result<Home, String> {
        let home = self.agent.home.clone().ok_or("this agent works in the project folder")?;
        self.stop_agent();
        let gone = self.agent.number;
        self.switch_agent(0)?;
        self.vcs.crew.parked.retain(|agent| agent.number != gone);
        self.set_status(format!("Closed {}; its folder {} stays", home.branch, home.folder));
        Ok(home)
    }

    /// Git changed the files of these folders for the user.
    pub(crate) fn note_for_agents(&mut self, folders: &[String]) {
        for agent in self.agents_mut() {
            agent.changes.note_git(folders);
        }
    }
}

/// The files of a list.
pub(crate) fn listed_paths(entries: &[StatusEntry]) -> std::collections::BTreeSet<String> {
    entries.iter().map(|entry| entry.path.clone()).collect()
}
