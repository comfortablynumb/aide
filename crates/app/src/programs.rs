//! Finding programs for a project, its own ones first, also from
//! another thread: the search reads many folders.

use crate::ide::Ide;
use aide_process::ProcessHost;
use aide_runner::Surroundings;
use aide_workspace::{parent_of, FileSystem};
use std::sync::Arc;

/// What is needed to find programs for the files below a folder.
#[derive(Clone)]
pub(crate) struct Programs {
    root: String,
    fs: Arc<dyn FileSystem>,
    processes: Arc<dyn ProcessHost>,
    search_path: String,
}

impl Programs {
    pub fn around<R>(&self, action: impl FnOnce(&Surroundings) -> R) -> R {
        let (fs, processes) = (&self.fs, &self.processes);
        action(&Surroundings {
            root: &self.root,
            find_program: &|name| processes.find_program(name),
            exists: &|path| fs.exists(path),
            read: &|path| fs.read_to_string(path).ok(),
            search_path: &self.search_path,
        })
    }
}

impl Ide {
    /// Finds programs for the file at `path`: those of the open folder
    /// count, or those of its own folder when none is open.
    pub(crate) fn programs(&self, path: &str) -> Programs {
        let open = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).filter(|root| aide_workspace::is_inside(path, root));
        Programs {
            root: open.or(parent_of(path)).unwrap_or_default().to_string(),
            fs: self.services.fs.clone(),
            processes: self.services.processes.clone(),
            search_path: self.services.system.env("PATH").unwrap_or_default(),
        }
    }
}
