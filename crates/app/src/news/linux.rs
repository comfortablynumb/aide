//! Linux: notifications through `notify-send`, which the desktops bring
//! along. They say what happened; a click on one leads nowhere.

use super::{News, Opened};
use std::process::{Command, Stdio};

pub(crate) fn show(news: &News, _opened: Opened) {
    let mut command = Command::new("notify-send");
    command.args(["--app-name=AIDE", "--icon=aide", "--", &news.title, &news.text]);

    if let Ok(mut started) = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        // Waited for, so that no ended process is left behind.
        std::thread::spawn(move || started.wait());
    }
}

/// The desktop takes its notifications away by itself.
pub(crate) fn withdraw() {}
