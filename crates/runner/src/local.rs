//! Programs a project brings along, in the `node_modules` of npm or in a
//! virtual environment of Python, which come before those installed for
//! the whole computer.

use aide_process::CommandSpec;

/// Folders a virtual environment is usually kept in.
const VENVS: [&str; 3] = [".venv", "venv", "env"];

/// What is asked about the computer to find a program.
pub struct Surroundings<'a> {
    /// The open folder.
    pub root: &'a str,
    /// Full path of an installed program.
    pub find_program: &'a dyn Fn(&str) -> Option<String>,
    pub exists: &'a dyn Fn(&str) -> bool,
    /// Where the system looks for programs: the variable `PATH`.
    pub search_path: &'a str,
    pub read: &'a dyn Fn(&str) -> Option<String>,
}

pub(crate) fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(folder, _)| folder).filter(|folder| !folder.is_empty())
}

/// The folders around a file, the nearest first, up to `root`.
pub(crate) fn folders<'a>(file: &'a str, root: &'a str) -> impl Iterator<Item = &'a str> {
    std::iter::successors(parent(file), |folder| parent(folder)).take_while(move |folder| folder.len() >= root.len() && folder.starts_with(root))
}

/// A virtual environment of Python.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Venv {
    pub folder: String,
    /// The folder of its programs.
    pub bin: String,
}

impl Venv {
    /// The environment of the project around `file`.
    pub fn around(file: &str, around: &Surroundings) -> Option<Self> {
        let candidates = folders(file, around.root).flat_map(|folder| VENVS.iter().map(move |name| format!("{folder}/{name}")));
        let folder = candidates.into_iter().find(|folder| (around.exists)(&format!("{folder}/pyvenv.cfg")))?;
        let windows = (around.exists)(&format!("{folder}/Scripts/python.exe"));
        let bin = format!("{folder}/{}", if windows { "Scripts" } else { "bin" });
        Some(Self { folder, bin })
    }

    /// Its own `name`, if it has one.
    pub fn program(&self, name: &str, around: &Surroundings) -> Option<String> {
        let candidates = [format!("{}/{name}.exe", self.bin), format!("{}/{name}", self.bin)];
        candidates.into_iter().find(|path| (around.exists)(path))
    }

    /// Has `command` run as it would after activating the environment in
    /// a shell; `path` is the search path of now.
    pub fn activate(&self, command: &mut CommandSpec, path: &str) {
        let separator = if cfg!(windows) { ';' } else { ':' };
        command.env.push(("VIRTUAL_ENV".to_string(), self.folder.clone()));
        command.env.push(("PATH".to_string(), format!("{}{separator}{path}", self.bin)));
    }
}

/// The program `name` that the project around `file` brings along.
pub(crate) fn own_program(name: &str, file: &str, around: &Surroundings) -> Option<String> {
    // npm puts a script for the shells beside the one for Windows.
    let names = if cfg!(windows) { [format!("{name}.cmd"), name.to_string()] } else { [name.to_string(), format!("{name}.cmd")] };
    let candidates = folders(file, around.root).flat_map(|folder| names.iter().map(move |name| format!("{folder}/node_modules/.bin/{name}")));
    let of_node = candidates.into_iter().find(|path| (around.exists)(path));
    of_node.or_else(|| Venv::around(file, around)?.program(name, around))
}

/// The program `name` for work on `file`: the project's own, else the one
/// installed for the whole computer.
pub fn local_program(name: &str, file: &str, around: &Surroundings) -> Option<String> {
    own_program(name, file, around).or_else(|| (around.find_program)(name))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A computer with `files`, and the programs `installed` in `/bin`.
    pub(crate) fn with_computer<R>(files: &[(&str, &str)], installed: &[&str], action: impl FnOnce(&Surroundings) -> R) -> R {
        let find_program = |name: &str| installed.contains(&name).then(|| format!("/bin/{name}"));
        let read = |path: &str| files.iter().find(|(file, _)| *file == path).map(|(_, text)| text.to_string());
        let exists = |path: &str| files.iter().any(|(file, _)| *file == path);
        action(&Surroundings { root: "/w", find_program: &find_program, exists: &exists, read: &read, search_path: "/usr/bin" })
    }

    #[test]
    fn a_projects_own_programs_come_first() {
        let files = [("/w/web/node_modules/.bin/eslint", ""), ("/w/.venv/pyvenv.cfg", ""), ("/w/.venv/bin/ruff", ""), ("/x/venv/pyvenv.cfg", "")];
        with_computer(&files, &["ruff", "eslint", "go"], |around| {
            assert_eq!(local_program("eslint", "/w/web/src/a.ts", around).unwrap(), "/w/web/node_modules/.bin/eslint");
            assert_eq!(local_program("eslint", "/w/a.ts", around).unwrap(), "/bin/eslint");
            assert_eq!(local_program("ruff", "/w/app/a.py", around).unwrap(), "/w/.venv/bin/ruff");
            assert_eq!(local_program("go", "/w/app/a.py", around).unwrap(), "/bin/go");
            assert_eq!(local_program("pylsp", "/w/app/a.py", around), None);
            assert_eq!(Venv::around("/x/a.py", around), None, "nothing outside the open folder is looked at");
        });
    }

    #[test]
    fn a_command_runs_as_in_the_activated_environment() {
        let files = [("/w/venv/pyvenv.cfg", ""), ("/w/venv/Scripts/python.exe", "")];
        let venv = with_computer(&files, &[], |around| Venv::around("/w/a.py", around)).unwrap();
        assert_eq!(venv, Venv { folder: "/w/venv".into(), bin: "/w/venv/Scripts".into() });
        let mut command = CommandSpec::new("pylsp");
        venv.activate(&mut command, "/usr/bin");
        assert_eq!(command.env[0], ("VIRTUAL_ENV".to_string(), "/w/venv".to_string()));
        assert!(command.env[1].1.starts_with("/w/venv/Scripts") && command.env[1].1.ends_with("/usr/bin"));
    }
}
