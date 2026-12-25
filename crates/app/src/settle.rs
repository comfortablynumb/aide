//! Work over a whole file that waits until somebody pauses typing.

const SETTLE_MS: u64 = 300;

#[derive(Debug, Default)]
pub(crate) struct Settle {
    /// The version of the text seen last, and when it was new.
    seen: Option<(u64, u64)>,
    due: Option<u64>,
}

impl Settle {
    /// Notes the version of the text; true while it changed just now.
    pub fn waits(&mut self, version: u64, now: u64) -> bool {
        let since = match self.seen {
            Some((known, since)) if known == version => since,
            _ => now,
        };
        self.seen = Some((version, since));
        let due = since + SETTLE_MS;
        self.due = (now < due).then_some(due);
        self.due.is_some()
    }

    /// Nothing is to be done any more.
    pub fn done(&mut self) {
        self.due = None;
    }

    /// How long until the work is to be done.
    pub fn wait(&self, now: u64) -> Option<u64> {
        self.due.map(|due| due.saturating_sub(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_from_the_last_change_on() {
        let mut settle = Settle::default();
        assert!(settle.waits(1, 0) && settle.waits(1, 100) && settle.waits(2, 200));
        assert_eq!(settle.wait(250), Some(250));
        assert!(!settle.waits(2, 500));
        assert_eq!(settle.wait(500), None);
    }
}
