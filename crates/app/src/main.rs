// Started from the desktop, a console program would open a console window
// beside its own. Terminals are attached to in `cli`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use aide_app::{cli, real_services, SystemClipboard};

fn main() {
    let services = real_services(Box::new(SystemClipboard::new()));

    match cli::Options::parse(std::env::args().skip(1)) {
        Ok(options) => std::process::exit(cli::run(options, services)),
        Err(message) => std::process::exit(cli::refuse(&message)),
    }
}
