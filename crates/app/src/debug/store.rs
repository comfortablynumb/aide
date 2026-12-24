//! Breakpoints are remembered per project in `.aide/breakpoints.json`.

use crate::ide::Ide;
use aide_dap::SourceBreakpoint;
use aide_workspace::relative_to;
use serde::{Deserialize, Serialize};

const FILE: &str = ".aide/breakpoints.json";

/// A saved breakpoint; `path` is relative to the project folder.
#[derive(Debug, Serialize, Deserialize)]
struct Stored {
    path: String,
    line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    log_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hits: Option<u32>,
}

impl Ide {
    /// Restores the breakpoints saved for the open folder.
    pub(crate) fn load_breakpoints(&mut self) {
        self.debug.breakpoints.clear();
        let Some(root) = self.workspace.as_ref().map(|workspace| workspace.root.clone()) else {
            return;
        };
        let stored = self.services.fs.read_to_string(&format!("{root}/{FILE}")).ok();
        let stored: Vec<Stored> = stored.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();

        for item in stored {
            let breakpoint = SourceBreakpoint { line: item.line, condition: item.condition, log_message: item.log_message, hits: item.hits };
            self.debug.breakpoints.entry(format!("{root}/{}", item.path)).or_default().push(breakpoint);
        }

        self.debug.saved = self.breakpoints_json(&root);
    }

    fn breakpoints_json(&self, root: &str) -> String {
        let inside = self.debug.breakpoints.iter().filter(|(path, _)| path.starts_with(root));
        let stored: Vec<Stored> = inside
            .flat_map(|(path, list)| {
                let stored = |item: &SourceBreakpoint| Stored {
                    path: relative_to(path, root).to_string(),
                    line: item.line,
                    condition: item.condition.clone(),
                    log_message: item.log_message.clone(),
                    hits: item.hits,
                };
                list.iter().map(stored)
            })
            .collect();
        serde_json::to_string_pretty(&stored).unwrap_or_default()
    }

    /// Writes the breakpoints of the open folder if they changed.
    pub(crate) fn save_breakpoints(&mut self) {
        let Some(root) = self.workspace.as_ref().map(|workspace| workspace.root.clone()) else {
            return;
        };
        let json = self.breakpoints_json(&root);

        if json == self.debug.saved {
            return;
        }

        let fs = &self.services.fs;
        let written = fs.create_dir_all(&format!("{root}/.aide")).and_then(|_| fs.write(&format!("{root}/{FILE}"), json.as_bytes()));

        match written {
            Ok(()) => self.debug.saved = json,
            Err(error) => self.set_status(format!("Breakpoints were not saved: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ide::Ide;
    use crate::services::test_services;
    use aide_dap::SourceBreakpoint;
    use aide_workspace::MemoryFs;

    #[test]
    fn breakpoints_survive_reopening_the_folder() {
        let fs = MemoryFs::new().with_file("/w/main.c", "int main() {\n  return 0;\n}\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.toggle_breakpoint("/w/main.c", 2);
        ide.set_breakpoint("/w/main.c", 3, Some(SourceBreakpoint { line: 3, condition: Some("x > 1".into()), log_message: None, hits: Some(3) }));
        let saved = ide.services.fs.read_to_string("/w/.aide/breakpoints.json").unwrap();
        assert!(saved.contains("\"path\": \"main.c\"") && saved.contains("x > 1"));
        ide.debug.breakpoints.clear();
        ide.open_folder("/w").unwrap();
        let lines: Vec<usize> = ide.debug.breakpoints["/w/main.c"].iter().map(|breakpoint| breakpoint.line).collect();
        assert_eq!(lines, vec![2, 3]);
        assert_eq!(ide.debug.breakpoints["/w/main.c"][1].hits, Some(3));
        assert_eq!(ide.debug.breakpoints["/w/main.c"][1].condition.as_deref(), Some("x > 1"));
        ide.toggle_breakpoint("/w/main.c", 2);
        ide.set_breakpoint("/w/main.c", 3, None);
        assert_eq!(ide.services.fs.read_to_string("/w/.aide/breakpoints.json").unwrap(), "[]");
    }
}
