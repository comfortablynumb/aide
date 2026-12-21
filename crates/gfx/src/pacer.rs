//! When frames are painted. A change is painted at once unless a frame
//! was shown a moment ago; then it is painted as soon as the shortest
//! time between frames has passed. It is never left to the system's own
//! repaint request, which arrives only once nothing else is queued and
//! so comes late while keys, mouse moves or background work keep coming.

use std::time::{Duration, Instant};

/// Shortest time between two frames.
pub(crate) const FRAME_INTERVAL: Duration = Duration::from_millis(7);

#[derive(Debug)]
pub(crate) struct FramePacer {
    last_frame: Instant,
    /// A change waits to be painted.
    due: bool,
}

impl FramePacer {
    pub(crate) fn new(now: Instant) -> Self {
        Self { last_frame: now, due: false }
    }

    /// Whether to paint now; `changed` says the app has something new
    /// to show. A change that has to wait is remembered.
    pub(crate) fn paint_now(&mut self, changed: bool, now: Instant) -> bool {
        self.due |= changed;
        self.due && now.duration_since(self.last_frame) >= FRAME_INTERVAL
    }

    /// A frame was shown.
    pub(crate) fn painted(&mut self, now: Instant) {
        self.last_frame = now;
        self.due = false;
    }

    /// When the change that waits may be painted.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.due.then(|| self.last_frame + FRAME_INTERVAL)
    }
}

/// How frames reach the screen. Waiting for the display (`Fifo`) holds
/// the UI thread for up to a whole refresh on every frame, and keys
/// typed meanwhile show late; AIDE paints only when something changed,
/// so it shows a frame as soon as it is drawn where the system can.
pub(crate) fn present_mode(supported: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    let preferred = [wgpu::PresentMode::Mailbox, wgpu::PresentMode::Immediate];
    preferred.into_iter().find(|mode| supported.contains(mode)).unwrap_or(wgpu::PresentMode::Fifo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::PresentMode;

    #[test]
    fn a_change_is_painted_at_once_or_when_the_interval_has_passed() {
        let start = Instant::now();
        let ms = |ms: u64| start + Duration::from_millis(ms);
        let mut pacer = FramePacer::new(start);
        assert!(!pacer.paint_now(false, ms(100)), "nothing changed");
        assert_eq!(pacer.deadline(), None);
        assert!(pacer.paint_now(true, ms(100)));
        pacer.painted(ms(100));
        assert!(!pacer.paint_now(true, ms(102)), "a frame was shown two milliseconds ago");
        assert_eq!(pacer.deadline(), Some(ms(107)), "the change is not forgotten");
        assert!(!pacer.paint_now(false, ms(105)));
        assert!(pacer.paint_now(false, ms(107)), "it is painted without another change");
        pacer.painted(ms(107));
        assert!(pacer.deadline().is_none() && !pacer.paint_now(false, ms(200)));
    }

    #[test]
    fn frames_do_not_wait_for_the_display_where_the_system_allows() {
        assert_eq!(present_mode(&[PresentMode::Fifo, PresentMode::Immediate, PresentMode::Mailbox]), PresentMode::Mailbox);
        assert_eq!(present_mode(&[PresentMode::Fifo, PresentMode::Immediate]), PresentMode::Immediate);
        assert_eq!(present_mode(&[PresentMode::Fifo]), PresentMode::Fifo);
        assert_eq!(present_mode(&[]), PresentMode::Fifo);
    }
}
