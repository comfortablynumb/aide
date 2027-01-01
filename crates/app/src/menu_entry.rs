//! AIDE in the menu of the system, so that it is found by its name: a
//! shortcut in the Start menu of Windows, an entry in the applications
//! menu of a Linux desktop. The installers make it with
//! `aide --add-to-menu`.

use crate::services::Services;

/// Where the system looks for applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMenu {
    /// Shortcuts in a folder (Windows).
    Start,
    /// Text files that describe the applications (Linux).
    Desktop,
    /// It finds them by itself (macOS).
    Bundles,
}

/// The icon and its size: the large one only where it is used.
#[cfg(target_os = "linux")]
const ICON: (u32, &[u8]) = (512, include_bytes!("../../../assets/aide.png"));
#[cfg(not(target_os = "linux"))]
const ICON: (u32, &[u8]) = (64, include_bytes!("../../../assets/aide-64.png"));

/// The entry of a Linux desktop. Its name, `aide.desktop`, is what the
/// windows are called for the desktop, which gives them the icon.
fn desktop_entry(program: &str) -> String {
    let quoted = program.replace('\\', "\\\\").replace('"', "\\\"");
    let head = "[Desktop Entry]\nType=Application\nName=AIDE\nGenericName=Code Editor\nComment=Native IDE for Rust, Go and C\n";
    format!("{head}Exec=\"{quoted}\" %F\nIcon=aide\nTerminal=false\nCategories=Development;IDE;\nStartupWMClass=aide\n")
}

/// Adds the entry for `program`, or brings it up to date; returns the
/// file it is in.
pub fn add_to_menu(services: &Services, program: &str) -> Result<String, String> {
    match services.system.app_menu() {
        AppMenu::Start => add_shortcut(services, program),
        AppMenu::Desktop => add_desktop_entry(services, program),
        AppMenu::Bundles => Err("macOS finds AIDE.app by itself; keep it in an Applications folder".to_string()),
    }
}

fn set_variable(services: &Services, name: &str) -> Option<String> {
    services.system.env(name).filter(|value| !value.is_empty())
}

fn write(services: &Services, file: &str, bytes: &[u8]) -> Result<(), String> {
    let folder = aide_workspace::parent_of(file).unwrap_or_default();
    services.fs.create_dir_all(folder).and_then(|()| services.fs.write(file, bytes)).map_err(|error| error.to_string())
}

fn add_shortcut(services: &Services, program: &str) -> Result<String, String> {
    let roaming = set_variable(services, "APPDATA").ok_or("APPDATA is not set")?;
    let folder = format!("{}/Microsoft/Windows/Start Menu/Programs", aide_workspace::normalize_path(&roaming));
    services.fs.create_dir_all(&folder).map_err(|error| error.to_string())?;
    let file = format!("{folder}/AIDE.lnk");
    services.system.save_shortcut(&file, program)?;
    Ok(file)
}

fn add_desktop_entry(services: &Services, program: &str) -> Result<String, String> {
    let home = || set_variable(services, "HOME").map(|home| format!("{home}/.local/share"));
    let data = set_variable(services, "XDG_DATA_HOME").or_else(home).ok_or("HOME is not set")?;
    let (size, icon) = ICON;
    write(services, &format!("{data}/icons/hicolor/{size}x{size}/apps/aide.png"), icon)?;
    let file = format!("{data}/applications/aide.desktop");
    write(services, &file, desktop_entry(program).as_bytes())?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, TestSystem};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn on(menu: AppMenu, env: &[(&str, &str)]) -> (Services, Arc<TestSystem>) {
        let system = Arc::new(TestSystem { menu: Some(menu), ..TestSystem::default() });
        system.env.lock().unwrap().extend(env.iter().map(|(name, value)| (name.to_string(), value.to_string())));
        (Services { system: system.clone(), ..test_services(MemoryFs::new()) }, system)
    }

    #[test]
    fn a_linux_desktop_gets_a_description_and_an_icon() {
        let (services, _) = on(AppMenu::Desktop, &[("HOME", "/home/me"), ("XDG_DATA_HOME", "")]);
        assert_eq!(add_to_menu(&services, "/home/me/my tools/aide").unwrap(), "/home/me/.local/share/applications/aide.desktop");
        let entry = services.fs.read_to_string("/home/me/.local/share/applications/aide.desktop").unwrap();
        assert!(entry.starts_with("[Desktop Entry]\n") && entry.contains("\nExec=\"/home/me/my tools/aide\" %F\n"), "{entry}");
        let icon = format!("/home/me/.local/share/icons/hicolor/{0}x{0}/apps/aide.png", ICON.0);
        assert!(services.fs.read(&icon).unwrap().starts_with(b"\x89PNG"));
        let (services, _) = on(AppMenu::Desktop, &[("HOME", "/home/me"), ("XDG_DATA_HOME", "/data")]);
        assert_eq!(add_to_menu(&services, "/bin/aide").unwrap(), "/data/applications/aide.desktop");
    }

    #[test]
    fn windows_gets_a_shortcut() {
        let (services, system) = on(AppMenu::Start, &[("APPDATA", "C:\\Users\\me\\AppData\\Roaming")]);
        let file = add_to_menu(&services, "C:/tools/aide.exe").unwrap();
        assert_eq!(file, "C:/Users/me/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/AIDE.lnk");
        assert_eq!(*system.shortcuts.lock().unwrap(), [(file, "C:/tools/aide.exe".to_string())]);
        assert!(add_to_menu(&on(AppMenu::Start, &[]).0, "C:/tools/aide.exe").is_err());
        assert!(add_to_menu(&on(AppMenu::Bundles, &[]).0, "/Applications/AIDE.app/Contents/MacOS/aide").is_err());
    }
}
