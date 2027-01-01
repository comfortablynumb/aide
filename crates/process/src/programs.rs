//! Where programs are found: on the search path, then in the folders
//! that installers of one user fill, which are often not on it.

use std::path::PathBuf;

/// The file names a program can have in a folder of the `PATH`, in the
/// order they are tried. On Windows the names it can start come first:
/// npm puts a shell script `npx` next to `npx.cmd`, and only the second
/// is a program there.
fn file_names(name: &str, windows: bool) -> Vec<String> {
    let extensions: &[&str] = if windows { &[".exe", ".cmd", ".bat", ""] } else { &[""] };
    extensions.iter().map(|extension| format!("{name}{extension}")).collect()
}

/// The folders that pipx and uv, Cargo, Go, .NET and npm install to for
/// one user, and the one of GitHub's program on Windows: what runs while
/// that is installed does not see the longer search path. `variable`
/// reads one of the environment.
fn user_folders(variable: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let set = |name: &str| variable(name).filter(|value| !value.is_empty());
    let home = set("HOME").or_else(|| set("USERPROFILE"));
    let below = |folder: &str| home.as_ref().map(|home| format!("{home}/{folder}"));
    let cargo = set("CARGO_HOME").map(|folder| format!("{folder}/bin")).or_else(|| below(".cargo/bin"));
    let go = set("GOPATH").map(|folder| format!("{folder}/bin")).or_else(|| below("go/bin"));
    let npm = set("APPDATA").map(|folder| format!("{folder}/npm"));
    let github = set("ProgramFiles").map(|folder| format!("{folder}/GitHub CLI"));
    [below(".local/bin"), cargo, go, below(".dotnet/tools"), npm, github].into_iter().flatten().collect()
}

fn first_in(folders: impl Iterator<Item = PathBuf>, name: &str) -> Option<String> {
    let names = file_names(name, cfg!(windows));
    let mut candidates = folders.flat_map(|folder| names.iter().map(move |name| folder.join(name)));
    candidates.find(|candidate| candidate.is_file()).map(|found| found.to_string_lossy().replace('\\', "/"))
}

/// The program `name` on the search path.
pub(crate) fn on_path(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    first_in(std::env::split_paths(&path), name)
}

/// The program `name` where it was installed for the user alone.
pub(crate) fn off_path(name: &str) -> Option<String> {
    first_in(user_folders(|variable| std::env::var(variable).ok()).into_iter().map(PathBuf::from), name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tries_the_names_it_can_start_before_the_bare_one() {
        assert_eq!(file_names("npx", true), ["npx.exe", "npx.cmd", "npx.bat", "npx"]);
        assert_eq!(file_names("npx", false), ["npx"]);
    }

    #[test]
    fn installers_of_one_user_have_folders_of_their_own() {
        let linux = |name: &str| (name == "HOME").then(|| "/home/me".to_string());
        assert_eq!(user_folders(linux), ["/home/me/.local/bin", "/home/me/.cargo/bin", "/home/me/go/bin", "/home/me/.dotnet/tools"]);
        let windows = |name: &str| match name {
            "USERPROFILE" => Some("C:/Users/me".to_string()),
            "APPDATA" => Some("C:/Users/me/AppData/Roaming".to_string()),
            "GOPATH" => Some("D:/go".to_string()),
            "ProgramFiles" => Some("C:/Program Files".to_string()),
            "HOME" => Some(String::new()),
            _ => None,
        };
        let folders = user_folders(windows);
        assert_eq!((folders[0].as_str(), folders[2].as_str(), folders[4].as_str()), ("C:/Users/me/.local/bin", "D:/go/bin", "C:/Users/me/AppData/Roaming/npm"));
        assert_eq!(folders[5], "C:/Program Files/GitHub CLI");
        assert!(user_folders(|_| None).is_empty());
    }
}
