//! Command line of the `aide` binary.

use crate::host::{run_windowed, HeadlessHost, WindowHost};
use crate::ide::Ide;
use crate::mcp::{read_endpoint, McpLink, McpOptions, McpStart};
use crate::platform::{bind_loopback, random_token};
use crate::services::Services;
use aide_agent::{run_bridge, serve, HttpPoster};
use aide_gfx::{Say, Waker};
use aide_tools::Level;
use aide_ui::Point;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const HEADLESS_POLL: Duration = Duration::from_millis(50);

pub const USAGE: &str = "\
AIDE - a native IDE for Rust, Go and C

Usage: aide [PATH]... [OPTIONS]

A PATH that is a folder opens as the project; a PATH that is a file opens
in an editor tab, wherever it is: `aide notes.txt`, `aide myproj ../todo.md`.

Options:
  --open <FILE>         Open a file in an editor tab (repeatable); a relative
                        FILE is looked up in the project folder
  --screenshot <PNG>    Render one frame without a window, save it and exit
  --size <W>x<H>        Window size in logical pixels (default 1280x800)
  --headless            Run without a window; serve agents until `window.quit`
  --trust               Run what the project brings along (language servers,
                        Git, builds) without asking, for this time
  --dev                 Developer mode, for working on AIDE itself: timers on
                        the hot paths and the dev.* tools (timings, memory,
                        benchmarks)
  --no-mcp              Do not start the MCP server
  --mcp-port <PORT>     Port for the MCP server on 127.0.0.1 (default: any free)
  --mcp-level <LEVEL>   Highest tool level agents may use: read, edit,
                        execute (default) or system
  --add-to-menu         Add AIDE to the Start menu (Windows) or the
                        applications menu (Linux) and exit

Commands:
  aide mcp              Bridge MCP over stdin/stdout to the running instance
  -h, --help            Show this help
";

/// Parsed command line.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// The first path given: the project folder, or a file to open.
    pub folder: Option<String>,
    /// Further paths: files from anywhere, relative to the current folder.
    pub files: Vec<String>,
    pub open: Vec<String>,
    pub screenshot: Option<String>,
    pub size: Point,
    pub help: bool,
    pub headless: bool,
    /// Only adds AIDE to the menu of the system.
    pub add_to_menu: bool,
    /// The folder is trusted without asking.
    pub trust: bool,
    /// Developer mode: timers and the `dev.*` tools.
    pub dev: bool,
    /// `aide mcp`: act as the stdio bridge instead of starting the IDE.
    pub bridge: bool,
    pub mcp: McpOptions,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: None,
            files: Vec::new(),
            open: Vec::new(),
            screenshot: None,
            size: Point::new(1280.0, 800.0),
            help: false,
            headless: false,
            add_to_menu: false,
            trust: false,
            dev: false,
            bridge: false,
            mcp: McpOptions::default(),
        }
    }
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => options.help = true,
                "--open" => options.open.push(value_of(&mut args, "--open")?),
                "--screenshot" => options.screenshot = Some(value_of(&mut args, "--screenshot")?),
                "--size" => options.size = parse_size(&value_of(&mut args, "--size")?)?,
                "--headless" => options.headless = true,
                "--trust" => options.trust = true,
                "--add-to-menu" => options.add_to_menu = true,
                "--dev" => options.dev = true,
                "--no-mcp" => options.mcp.enabled = false,
                "--mcp-port" => options.mcp.port = value_of(&mut args, "--mcp-port")?.parse().map_err(|_| "invalid port".to_string())?,
                "--mcp-level" => options.mcp.max_level = parse_level(&value_of(&mut args, "--mcp-level")?)?,
                "mcp" if options.folder.is_none() && !options.bridge => options.bridge = true,
                flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
                _ if options.folder.is_some() => options.files.push(arg),
                _ => options.folder = Some(arg),
            }
        }

        Ok(options)
    }
}

fn value_of(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("`{flag}` needs a value"))
}

fn parse_size(text: &str) -> Result<Point, String> {
    let parsed = text.split_once('x').and_then(|(w, h)| Some(Point::new(w.parse().ok()?, h.parse().ok()?)));
    parsed.filter(|size| size.x >= 200.0 && size.y >= 150.0).ok_or_else(|| format!("invalid size `{text}`, expected e.g. 1280x800"))
}

fn parse_level(text: &str) -> Result<Level, String> {
    match text {
        "read" => Ok(Level::Read),
        "edit" => Ok(Level::Edit),
        "execute" => Ok(Level::Execute),
        "system" => Ok(Level::System),
        other => Err(format!("unknown level `{other}`")),
    }
}

/// Says what is wrong with the command line; returns the process exit code.
pub fn refuse(message: &str) -> i32 {
    crate::platform::attach_terminal();
    eprintln!("aide: {message}\n\n{USAGE}");
    2
}

/// Runs the IDE as the options ask; returns the process exit code.
pub fn run(options: Options, services: Services) -> i32 {
    let windowed = !options.headless && options.screenshot.is_none();

    if options.help || options.bridge || options.add_to_menu || !windowed {
        crate::platform::attach_terminal();
    }

    if options.help {
        println!("{USAGE}");
        return 0;
    }

    if options.bridge {
        return exit_code(run_stdio_bridge(&services));
    }

    if options.add_to_menu {
        return exit_code(add_to_menu(&services));
    }

    // A project that is open already: its window comes to the front.
    if windowed && options.folder.as_ref().is_some_and(|folder| crate::taskbar::hand_over(&services, folder)) {
        return 0;
    }

    if options.trust {
        services.gate.keep_open();
    }

    let started = services.clock.now_us();

    if windowed {
        return exit_code(run_window(services, options, started));
    }

    let ide = load_ide(services, (&options, started), Rc::new(|_| {}));
    exit_code(match &options.screenshot {
        Some(path) => save_screenshot(ide, &options, path),
        None => run_headless(ide, &options),
    })
}

/// Puts this program in the menu of the system and says where.
fn add_to_menu(services: &Services) -> Result<(), String> {
    let program = crate::platform::own_executable().ok_or("the path of this program is not known")?;
    println!("Added AIDE to the menu: {}", crate::menu_entry::add_to_menu(services, &program)?);
    Ok(())
}

/// Makes the IDE and opens what the command line names; `say` tells the
/// user what is being loaded. `started` is when the program started.
fn load_ide(services: Services, (options, started): (&Options, u64), say: Say) -> Ide {
    let mut ide = Ide::new(services);
    ide.os.loading = Some(say);

    if options.dev {
        ide.enable_dev(started);
        ide.dev_mark("ide_created");
    }

    if ide.services.system.awaits_environment() {
        ide.say_loading("Asking your shell for its PATH\u{2026}");
        ide.services.system.adopt_environment();
    }

    if let Err(message) = open_initial(&mut ide, options) {
        eprintln!("aide: {message}");
        ide.set_status(message);
    }

    ide.dev_mark("project_opened");
    ide.os.loading = None;
    ide
}

fn exit_code(result: Result<(), String>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(message) => {
            crate::platform::attach_terminal();
            eprintln!("aide: {message}");
            1
        }
    }
}

fn run_stdio_bridge(services: &Services) -> Result<(), String> {
    let endpoint = read_endpoint(services)?;
    let poster = HttpPoster { endpoint };
    run_bridge(std::io::stdin().lock(), std::io::stdout().lock(), &poster).map_err(|error| error.to_string())
}

/// Binds the socket and starts the MCP server for `ide`.
fn start_mcp(ide: &mut Ide, options: &McpOptions, wake: Waker) -> Result<McpLink, String> {
    let listener = bind_loopback(options.port)?;
    let port = listener.local_addr().map_err(|error| error.to_string())?.port();
    let start = McpStart { port, token: random_token()?, pid: std::process::id(), options: options.clone() };
    let (link, server) = McpLink::start(ide, start, wake)?;
    ide.agent.mcp_bridge = crate::platform::own_executable().map(|command| aide_acp::McpServerSpec { name: "aide".into(), command, args: vec!["mcp".into()] });
    serve(listener, server);
    Ok(link)
}

fn run_window(services: Services, options: Options, started: u64) -> Result<(), String> {
    crate::platform::group_instances();
    let size = options.size;
    let load = move |say: Say| window_host(load_ide(services, (&options, started), say), &options);
    run_windowed(load, size).map_err(|error| error.to_string())
}

fn window_host(ide: Ide, options: &Options) -> WindowHost {
    let link: Rc<RefCell<Option<McpLink>>> = Rc::default();
    let (starter, drainer, mcp) = (link.clone(), link.clone(), options.mcp.clone());
    WindowHost::new(ide)
        .on_start(move |ide, waker| {
            if mcp.enabled {
                match start_mcp(ide, &mcp, waker) {
                    Ok(started) => *starter.borrow_mut() = Some(started),
                    Err(message) => ide.set_status(format!("MCP server not started: {message}")),
                }
            }

            ide.enable_taskbar();
            ide.services.system.watch_quit(ide.waker.clone());
            ide.dev_mark("servers_started");
        })
        .on_wake(move |ide| {
            if let Some(link) = drainer.borrow().as_ref() {
                link.drain(ide);
            }
        })
        .on_exit(move |ide| {
            ide.leave_taskbar();

            if let Some(link) = link.borrow().as_ref() {
                link.stop(ide);
            }
        })
}

fn run_headless(ide: Ide, options: &Options) -> Result<(), String> {
    let mut host = HeadlessHost::new(ide, options.size).map_err(|error| error.to_string())?;
    let link = start_mcp(&mut host.ide, &options.mcp, Arc::new(|| {}))?;
    println!("{}", link.endpoint.to_json());
    host.ide.dev_mark("servers_started");

    while !host.ide.should_exit() && link.wait(&mut host.ide, HEADLESS_POLL) {
        host.pump();
    }

    link.stop(&mut host.ide);
    Ok(())
}

fn open_initial(ide: &mut Ide, options: &Options) -> Result<(), String> {
    let mut files = options.files.clone();

    match &options.folder {
        // The first path may be a file: it opens without a project.
        Some(path) if !ide.is_folder(path) => {
            ide.load_user_settings();
            files.insert(0, path.clone());
        }
        Some(folder) => ide.open_folder(folder).map_err(|error| error.to_string())?,
        None => {
            ide.load_user_settings();
            ide.restore_unsaved();
        }
    }

    for file in &files {
        let path = ide.services.fs.absolute(file);
        ide.open_file(&path).map_err(|error| error.to_string())?;
    }

    for file in &options.open {
        let path = crate::commands::resolve_path(ide, file);
        ide.open_file(&path).map_err(|error| error.to_string())?;
    }

    Ok(())
}

fn save_screenshot(ide: Ide, options: &Options, path: &str) -> Result<(), String> {
    let mut host = HeadlessHost::new(ide, options.size).map_err(|error| error.to_string())?;
    let png = host.screenshot().map_err(|error| error.to_string())?;
    host.ide.services.fs.write(path, &png).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        Options::parse(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn parses_folder_and_flags() {
        let options = parse(&["proj", "--open", "a.rs", "--open", "b.rs", "--size", "800x600", "--screenshot", "s.png"]).unwrap();
        assert_eq!(options.folder.as_deref(), Some("proj"));
        assert_eq!(options.open, vec!["a.rs", "b.rs"]);
        assert_eq!(options.size, Point::new(800.0, 600.0));
        assert_eq!(options.screenshot.as_deref(), Some("s.png"));
        assert!(!options.trust && parse(&["proj", "--trust"]).unwrap().trust);
        assert!(!options.add_to_menu && parse(&["--add-to-menu"]).unwrap().add_to_menu);
    }

    #[test]
    fn paths_open_a_project_and_files_from_anywhere() {
        use crate::services::test_services;
        use aide_workspace::MemoryFs;
        let fs = || MemoryFs::new().with_file("/w/a.rs", "").with_file("/elsewhere/notes.txt", "hi");
        let mut ide = Ide::new(test_services(fs()));
        open_initial(&mut ide, &parse(&["/w", "/elsewhere/notes.txt", "--open", "a.rs"]).unwrap()).unwrap();
        let open: Vec<String> = ide.editors.document_tabs().into_iter().filter_map(|tab| ide.editors.document(tab)?.path.clone()).collect();
        assert_eq!((ide.workspace.as_ref().unwrap().root.as_str(), open), ("/w", vec!["/elsewhere/notes.txt".to_string(), "/w/a.rs".to_string()]));
        let mut ide = Ide::new(test_services(fs()));
        open_initial(&mut ide, &parse(&["/elsewhere/notes.txt"]).unwrap()).unwrap();
        assert!(ide.workspace.is_none(), "a file alone opens without a project");
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/elsewhere/notes.txt"));
        assert!(open_initial(&mut Ide::new(test_services(fs())), &parse(&["/missing"]).unwrap()).is_err());
    }

    #[test]
    fn parses_mcp_options_and_the_bridge_command() {
        let options = parse(&["--headless", "--mcp-port", "7000", "--mcp-level", "read"]).unwrap();
        assert!(options.headless && options.mcp.enabled);
        assert_eq!((options.mcp.port, options.mcp.max_level), (7000, Level::Read));
        assert!(parse(&["mcp"]).unwrap().bridge);
        assert!(!parse(&["--no-mcp"]).unwrap().mcp.enabled);
        assert!(parse(&["--mcp-level", "root"]).is_err());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse(&["--size", "big"]).is_err());
        assert!(parse(&["--open"]).is_err());
        assert!(parse(&["--wat"]).is_err());
    }
}
