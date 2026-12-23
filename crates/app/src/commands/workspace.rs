use super::fail;
use crate::fileops::Deletion;
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use aide_workspace::{normalize_path, relative_to, FileKind};
use serde::{Deserialize, Serialize};

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("workspace", "The open folder: roots, file listing and the file tree.");
    registry.toolset("files", "Read, write, create, rename and delete files on disk.");
    register_workspace(registry);
    register_files(registry);
}

#[derive(Deserialize, JsonSchema)]
struct DeleteArgs {
    /// Absolute path, or a path relative to the workspace root.
    path: String,
    /// Delete it for good instead of moving it to the trash.
    #[serde(default)]
    permanently: bool,
}

#[derive(Deserialize, JsonSchema)]
struct PathArgs {
    /// Absolute path, or a path relative to the workspace root.
    path: String,
}

#[derive(Deserialize, JsonSchema)]
struct ListArgs {
    /// Only paths containing this text are returned.
    contains: Option<String>,
    /// Maximum number of paths (default 500).
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct TreeArgs {
    /// Directory to list; defaults to the workspace root.
    path: Option<String>,
}

#[derive(Serialize)]
struct WorkspaceInfo {
    root: Option<String>,
    files: usize,
    project_markers: Vec<String>,
    open_files: Vec<String>,
    languages: Vec<String>,
}

#[derive(Serialize)]
struct TreeEntry {
    name: String,
    path: String,
    is_dir: bool,
}

fn register_workspace(registry: &mut Registry<Ide>) {
    let open = ToolSpec::new("workspace.open_folder", Level::Edit, "Opens a folder as the workspace and scans it (gitignore-aware).");
    registry.add(open, |ide: &mut Ide, args: PathArgs| ide.open_folder(&args.path).map_err(fail));
    let reload = ToolSpec::new(
        "workspace.reload",
        Level::Edit,
        "Reads the workspace folder again from disk: the tree keeps its open folders, and open files changed outside AIDE are noticed.",
    )
    .command("Reload All from Disk");
    registry.add(reload, |ide: &mut Ide, _: NoArgs| ide.reload_workspace().map_err(ToolError::failed));
    let info = ToolSpec::new("workspace.info", Level::Read, "Workspace root, file count, project markers, open files and known languages.");
    registry.add(info, |ide: &mut Ide, _: NoArgs| Ok(workspace_info(ide)));
    let roots = ToolSpec::new("workspace.list_roots", Level::Read, "Lists the workspace root folders.");
    registry.add(roots, |ide: &mut Ide, _: NoArgs| Ok(ide.workspace.iter().map(|w| w.root.clone()).collect::<Vec<_>>()));
    let list = ToolSpec::new("workspace.list_files", Level::Read, "Lists workspace files as paths relative to the root.");
    registry.add(list, |ide: &mut Ide, args: ListArgs| list_files(ide, &args));
    let tree = ToolSpec::new("workspace.file_tree", Level::Read, "Lists the direct children of a directory, folders first.");
    registry.add(tree, |ide: &mut Ide, args: TreeArgs| file_tree(ide, args.path.as_deref()));
}

/// Resolves a tool path argument against the workspace root.
pub(crate) fn resolve_path(ide: &Ide, path: &str) -> String {
    let path = normalize_path(path);
    let is_absolute = path.starts_with('/') || path.chars().nth(1) == Some(':');

    match (&ide.workspace, is_absolute) {
        (Some(workspace), false) => format!("{}/{}", workspace.root, path),
        _ => path,
    }
}

fn workspace_info(ide: &Ide) -> WorkspaceInfo {
    let open_files = (0..ide.editors.tabs.len()).filter_map(|index| ide.editors.document(index)?.path.clone()).collect();
    let languages = ide.languages.registry().all().iter().map(|config| config.name().to_string()).collect();

    match &ide.workspace {
        Some(workspace) => WorkspaceInfo {
            root: Some(workspace.root.clone()),
            files: workspace.index.files().count(),
            project_markers: workspace.index.project_markers().iter().map(|path| path.to_string()).collect(),
            open_files,
            languages,
        },
        None => WorkspaceInfo { root: None, files: 0, project_markers: Vec::new(), open_files, languages },
    }
}

fn list_files(ide: &Ide, args: &ListArgs) -> Result<Vec<String>, ToolError> {
    let workspace = ide.workspace.as_ref().ok_or_else(|| ToolError::failed("no folder is open"))?;
    let needle = args.contains.as_deref().unwrap_or("");

    Ok(workspace
        .index
        .files()
        .map(|path| relative_to(path, &workspace.root))
        .filter(|path| path.contains(needle))
        .take(args.limit.unwrap_or(500))
        .map(str::to_string)
        .collect())
}

fn file_tree(ide: &Ide, path: Option<&str>) -> Result<Vec<TreeEntry>, ToolError> {
    let workspace = ide.workspace.as_ref().ok_or_else(|| ToolError::failed("no folder is open"))?;
    let dir = path.map(|path| resolve_path(ide, path)).unwrap_or_else(|| workspace.root.clone());

    Ok(workspace
        .index
        .children(&dir)
        .into_iter()
        .map(|entry| TreeEntry { name: aide_workspace::file_name_of(&entry.path).to_string(), path: entry.path, is_dir: entry.is_dir })
        .collect())
}

#[derive(Deserialize, JsonSchema)]
struct WriteArgs {
    /// Absolute path, or a path relative to the workspace root.
    path: String,
    /// Full new content of the file.
    content: String,
}

#[derive(Deserialize, JsonSchema)]
struct RenameArgs {
    from: String,
    to: String,
}

#[derive(Deserialize, JsonSchema)]
struct GlobArgs {
    /// Pattern with `*` wildcards matched against workspace-relative paths, e.g. `src/*.rs`.
    pattern: String,
}

#[derive(Serialize)]
struct StatInfo {
    path: String,
    is_dir: bool,
    len: u64,
    modified_ms: u64,
}

fn register_files(registry: &mut Registry<Ide>) {
    let read = ToolSpec::new("files.read", Level::Read, "Reads a file from disk as text (not the unsaved editor buffer; see text.get_text).");
    registry.add(read, |ide: &mut Ide, args: PathArgs| ide.services.fs.read_to_string(&resolve_path(ide, &args.path)).map_err(fail));
    let write = ToolSpec::new("files.write", Level::Edit, "Writes a file on disk, replacing its content, and adds it to the workspace index.");
    registry.add(write, |ide: &mut Ide, args: WriteArgs| write_file(ide, &args));
    let create = ToolSpec::new("files.create", Level::Edit, "Creates a new file; fails if it already exists.");
    registry.add(create, |ide: &mut Ide, args: WriteArgs| {
        if ide.services.fs.exists(&resolve_path(ide, &args.path)) {
            return Err(ToolError::failed(format!("{} already exists", args.path)));
        }

        write_file(ide, &args)
    });
    let delete =
        ToolSpec::new("files.delete", Level::Edit, "Moves a file or directory to the system's trash and closes its tab; `permanently` deletes it for good.");
    registry.add(delete, |ide: &mut Ide, args: DeleteArgs| delete_path(ide, &args));
    let rename = ToolSpec::new("files.rename", Level::Edit, "Renames or moves a file on disk.");
    registry.add(rename, |ide: &mut Ide, args: RenameArgs| rename_path(ide, &args));
    let stat = ToolSpec::new("files.stat", Level::Read, "Returns kind, size and modification time of a path.");
    registry.add(stat, |ide: &mut Ide, args: PathArgs| stat_path(ide, &args.path));
    let glob = ToolSpec::new("files.glob", Level::Read, "Lists workspace files whose relative path matches a `*` wildcard pattern.");
    registry.add(glob, |ide: &mut Ide, args: GlobArgs| glob_files(ide, &args.pattern));
}

/// Resolves a path that a tool is about to change; only paths inside the
/// open folder are accepted.
fn writable_path(ide: &Ide, path: &str) -> Result<String, ToolError> {
    ide.workspace_path(&resolve_path(ide, path)).map_err(ToolError::failed)
}

fn write_file(ide: &mut Ide, args: &WriteArgs) -> Result<String, ToolError> {
    let path = writable_path(ide, &args.path)?;

    if let Some(parent) = aide_workspace::parent_of(&path) {
        ide.services.fs.create_dir_all(parent).map_err(fail)?;
    }

    ide.keep_version(&path, crate::local_history::Reason::Agent);
    ide.services.fs.write(&path, args.content.as_bytes()).map_err(fail)?;

    if let Some(workspace) = &mut ide.workspace {
        workspace.index.insert(&path, false);
    }

    ide.request_redraw();
    Ok(path)
}

fn delete_path(ide: &mut Ide, args: &DeleteArgs) -> Result<(), ToolError> {
    let path = writable_path(ide, &args.path)?;
    let how = if args.permanently { Deletion::Forever } else { Deletion::ToTrash };
    ide.delete_from_disk(&path, how).map_err(ToolError::failed)?;

    if let Some(workspace) = &mut ide.workspace {
        workspace.index.remove(&path);
    }

    if let Some(index) = ide.editors.find_path(&path) {
        ide.close_tab(index);
    }

    Ok(())
}

fn rename_path(ide: &mut Ide, args: &RenameArgs) -> Result<String, ToolError> {
    let from = writable_path(ide, &args.from)?;
    let to = writable_path(ide, &args.to)?;
    ide.services.fs.rename(&from, &to).map_err(fail)?;

    if let Some(workspace) = &mut ide.workspace {
        workspace.index.remove(&from);
        workspace.index.insert(&to, false);
    }

    if let Some((document, _)) = ide.editors.find_path(&from).and_then(|index| ide.editors.pair_mut(index)) {
        document.path = Some(to.clone());
    }

    ide.request_redraw();
    Ok(to)
}

fn stat_path(ide: &Ide, path: &str) -> Result<StatInfo, ToolError> {
    let path = resolve_path(ide, path);
    let stat = ide.services.fs.stat(&path).map_err(fail)?;
    Ok(StatInfo { path, is_dir: stat.kind == FileKind::Directory, len: stat.len, modified_ms: stat.modified_ms })
}

fn glob_files(ide: &Ide, pattern: &str) -> Result<Vec<String>, ToolError> {
    let workspace = ide.workspace.as_ref().ok_or_else(|| ToolError::failed("no folder is open"))?;
    Ok(workspace
        .index
        .files()
        .map(|path| relative_to(path, &workspace.root))
        .filter(|path| aide_workspace::glob_match(pattern, path))
        .map(str::to_string)
        .collect())
}

#[cfg(test)]
mod tests {
    use crate::ide::Ide;
    use crate::services::test_services_with;
    use aide_process::MockProcessHost;
    use aide_workspace::MemoryFs;
    use serde_json::json;

    #[test]
    fn file_tools_change_nothing_outside_the_open_folder() {
        let fs = MemoryFs::new().with_file("/w/a.txt", "a").with_file("/x/b.txt", "b");
        let mut ide = Ide::new(test_services_with(fs, MockProcessHost::new()));
        ide.open_folder("/w").unwrap();
        assert!(ide.run_command("files.write", json!({ "path": "/x/b.txt", "content": "changed" })).is_err());
        assert!(ide.run_command("files.write", json!({ "path": "../x/c.txt", "content": "new" })).is_err());
        assert!(ide.run_command("files.delete", json!({ "path": "/x/b.txt" })).is_err());
        assert!(ide.run_command("files.rename", json!({ "from": "a.txt", "to": "/x/a.txt" })).is_err());
        assert_eq!(ide.services.fs.read_to_string("/x/b.txt").unwrap(), "b");
        ide.run_command("files.write", json!({ "path": "sub/c.txt", "content": "new" })).unwrap();
        assert_eq!(ide.services.fs.read_to_string("/w/sub/c.txt").unwrap(), "new");
        assert_eq!(ide.run_command("files.read", json!({ "path": "/x/b.txt" })).unwrap(), "b");
    }
}
