//! Notices that a program in a terminal has stopped working. The programs
//! of agents show that they work with something that moves, and stand
//! still when they are done or wait for an answer.

/// What is written this soon after a key is its echo, no work.
const ECHO_MS: u64 = 700;
/// Writing for this long is work, whoever asked for it.
const WORK_MS: u64 = 3000;
/// A program that writes nothing for this long has stopped.
const SILENT_MS: u64 = 4000;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Watch {
    /// When the writing began that was not interrupted since.
    since: Option<u64>,
    wrote: u64,
    /// The user has sent a line, and no work was seen for it yet.
    asked: bool,
    at_work: bool,
}

impl Watch {
    /// The user sent the program a line.
    pub(crate) fn asked(&mut self) {
        self.asked = true;
    }

    /// The program wrote something; `typed` is when the last key went
    /// to it.
    pub(crate) fn wrote(&mut self, now: u64, typed: u64) {
        self.wrote = now;

        if now.saturating_sub(typed) < ECHO_MS {
            self.since = None;
            return;
        }

        let since = *self.since.get_or_insert(now);

        if self.asked || now - since >= WORK_MS {
            (self.asked, self.at_work) = (false, true);
        }
    }

    /// The program called the user itself: its silence says no more.
    pub(crate) fn called(&mut self) {
        (self.since, self.at_work) = (None, false);
    }

    /// Whether it stopped working; true once.
    pub(crate) fn has_stopped(&mut self, now: u64) -> bool {
        if now.saturating_sub(self.wrote) < SILENT_MS {
            return false;
        }

        self.since = None;
        std::mem::take(&mut self.at_work)
    }

    /// How long until it can be said that a program at work has stopped.
    pub(crate) fn wait(&self, now: u64) -> Option<u64> {
        self.at_work.then(|| (self.wrote + SILENT_MS).saturating_sub(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes every 100 ms from `from` to `to`, as a program does whose
    /// picture moves; the last key was at `typed`.
    fn moves(watch: &mut Watch, (from, to): (u64, u64), typed: u64) {
        (from..=to).step_by(100).for_each(|now| watch.wrote(now, typed));
    }

    #[test]
    fn a_program_that_was_asked_and_falls_silent_has_stopped_once() {
        let mut watch = Watch::default();
        watch.asked();
        moves(&mut watch, (10_000, 12_000), 10_000);
        assert!(!watch.has_stopped(12_100) && !watch.has_stopped(15_999), "a pause is no end");
        assert_eq!((watch.wait(12_100), watch.wait(16_500)), (Some(3_900), Some(0)));
        assert!(watch.has_stopped(16_000) && !watch.has_stopped(16_100) && !watch.has_stopped(90_000));
        assert_eq!(watch.wait(16_100), None);
    }

    #[test]
    fn typing_is_no_work_however_long_it_takes() {
        let mut watch = Watch::default();

        for now in (10_000..20_000).step_by(200) {
            watch.wrote(now + 20, now);
        }

        assert!(!watch.has_stopped(30_000), "a prompt was typed and left there");
        // A line more in the prompt: nothing but its echo is written.
        watch.asked();
        watch.wrote(30_020, 30_000);
        assert!(!watch.has_stopped(40_000));
        // Then it is sent, and the program works on it.
        moves(&mut watch, (40_000, 41_000), 40_000);
        assert!(watch.has_stopped(45_000));
    }

    #[test]
    fn work_that_nobody_asked_for_counts_once_it_lasts() {
        let mut watch = Watch::default();
        moves(&mut watch, (10_000, 11_000), 0);
        assert!(!watch.has_stopped(20_000), "it drew its first screen");
        moves(&mut watch, (30_000, 33_500), 0);
        assert!(watch.has_stopped(40_000), "it went on by itself");
        // A line that is renewed now and then is no work either.
        (50_000..80_000).step_by(5_000).for_each(|now| {
            watch.wrote(now, 0);
            assert!(!watch.has_stopped(now + 4_500));
        });
    }

    #[test]
    fn a_program_that_called_is_not_reported_again_until_it_worked_again() {
        let mut watch = Watch::default();
        watch.asked();
        moves(&mut watch, (10_000, 20_000), 0);
        watch.called();
        assert!(watch.wait(20_000).is_none() && !watch.has_stopped(30_000));
        moves(&mut watch, (40_000, 44_000), 0);
        assert!(watch.has_stopped(50_000));
    }
}
