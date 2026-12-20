use aide_app::{cli, real_services, SystemClipboard};

fn main() {
    let services = real_services(Box::new(SystemClipboard::new()));

    match cli::Options::parse(std::env::args().skip(1)) {
        Ok(options) => std::process::exit(cli::run(options, services)),
        Err(message) => {
            eprintln!("aide: {message}\n\n{}", cli::USAGE);
            std::process::exit(2);
        }
    }
}
