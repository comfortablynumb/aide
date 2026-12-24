//! Where the links and images of a Markdown file lead.

use crate::ide::{Focus, Ide};
use crate::run::Location;
use aide_workspace::{normalize_path, parent_of, FileKind};

/// Letters, digits, `-` and `_` of a heading, in the form links to it
/// use: `#getting-started`.
pub(super) fn slug(heading: &str) -> String {
    let letter = |c: char| match c {
        ' ' => Some('-'),
        '-' | '_' => Some(c),
        _ => c.is_alphanumeric().then_some(c),
    };
    heading.trim().to_lowercase().chars().filter_map(letter).collect()
}

/// `%20` and the like as the letters they stand for.
fn unescape(text: &str) -> String {
    let (bytes, mut plain, mut at) = (text.as_bytes(), Vec::new(), 0);

    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3).and_then(|code| u8::from_str_radix(code, 16).ok())).flatten();
        plain.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }

    String::from_utf8(plain).unwrap_or_else(|_| text.to_string())
}

/// Addresses that are handed to the browser or the mail program. Others
/// could start any program, so they are not opened.
fn is_web(target: &str) -> bool {
    let target = target.to_ascii_lowercase();
    ["https://", "http://", "mailto:"].iter().any(|scheme| target.starts_with(scheme))
}

/// Whether the target begins with a scheme, as in `ftp:`; a drive letter
/// is none.
fn has_scheme(target: &str) -> bool {
    let end = target.find([':', '/', '\\', '#']).filter(|end| target[*end..].starts_with(':'));
    end.is_some_and(|end| end > 1) || target.starts_with("//")
}

/// The file `target` names in the Markdown file `from`; one that begins
/// with a slash is looked for from the project on.
pub(super) fn file_of(target: &str, from: &str, root: Option<&str>) -> Option<String> {
    let target = unescape(target.split(['#', '?']).next()?);

    if target.is_empty() || has_scheme(&target) {
        return None;
    }

    let path = match (target.strip_prefix('/'), root) {
        (Some(inside), Some(root)) => format!("{root}/{inside}"),
        _ if target.starts_with('/') || target.get(1..2) == Some(":") => target,
        _ => format!("{}/{target}", parent_of(from)?),
    };
    Some(normalize_path(&path))
}

/// The line in `#L12`.
fn line_of(fragment: &str) -> Option<usize> {
    let digits = fragment.strip_prefix('L')?;
    digits.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok().filter(|line| *line > 0)
}

impl Ide {
    /// Follows link number `index` of the rendered view.
    pub(crate) fn click_markdown_link(&mut self, index: usize) {
        self.focus = Focus::Editor;
        let target = self.editors.previews.laid.as_ref().and_then(|laid| laid.links.get(index)).cloned();

        if let Some(Err(error)) = target.map(|target| self.open_markdown_link(&target)) {
            self.set_status(error);
        }
    }

    /// Opens what a link of the active Markdown file leads to: a page in
    /// the browser, a heading, a file or a folder.
    pub fn open_markdown_link(&mut self, target: &str) -> Result<(), String> {
        let target = target.trim();

        if is_web(target) {
            self.services.system.open_url(target)?;
            self.set_status(format!("Opened {target}"));
            return Ok(());
        }

        let (_, fragment) = target.split_once('#').unwrap_or((target, ""));

        if target.starts_with('#') {
            return self.go_to_heading(fragment);
        }

        let from = self.editors.active_document().and_then(|document| document.path.clone()).ok_or("the file has no folder yet")?;
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone());
        let path = file_of(target, &from, root.as_deref()).ok_or_else(|| format!("AIDE does not open links such as {target}"))?;
        self.open_linked(&path, fragment)
    }

    fn open_linked(&mut self, path: &str, fragment: &str) -> Result<(), String> {
        let stat = self.services.fs.stat(path).map_err(|_| format!("there is no {path}"))?;

        if stat.kind == FileKind::Directory {
            return self.show_linked_folder(path);
        }

        if let Some(line) = line_of(fragment) {
            return self.open_location(&Location { path: path.to_string(), line, column: 1 }).map_err(|error| error.to_string());
        }

        let view = self.markdown_view();
        self.leave_place();
        self.open_file(path).map_err(|error| error.to_string())?;

        if self.has_markdown_view() {
            // The next page is read the way this one was.
            self.show_markdown(view)?;

            if !fragment.is_empty() {
                self.editors.previews.go_to = Some(slug(fragment));
            }
        }

        Ok(())
    }

    fn show_linked_folder(&mut self, path: &str) -> Result<(), String> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or("no folder is open")?;

        if !path.starts_with(&root) {
            return Err(format!("{path} is outside the project"));
        }

        self.dock.show("project");
        self.tree.reveal(path, &root);
        self.focus = Focus::Tree;
        Ok(())
    }

    fn go_to_heading(&mut self, fragment: &str) -> Result<(), String> {
        let wanted = slug(&unescape(fragment));
        let known = self.editors.previews.laid.as_ref().is_some_and(|laid| laid.heading(&wanted).is_some());

        if !known {
            return Err(format!("there is no heading #{fragment}"));
        }

        self.editors.previews.go_to = Some(wanted);
        self.request_redraw();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_name_files_beside_the_text_or_in_the_project() {
        let file = |target: &str| file_of(target, "/w/docs/a.md", Some("/w"));
        assert_eq!(file("../src/my%20file.rs#L3").as_deref(), Some("/w/src/my file.rs"));
        assert_eq!(file("b.md?x=1").as_deref(), Some("/w/docs/b.md"));
        assert_eq!(file("/README.md").as_deref(), Some("/w/README.md"));
        assert_eq!(file("C:/x/y.png").as_deref(), Some("C:/x/y.png"));
        assert_eq!(["javascript:alert(1)", "file:///c:/x.exe", "//host/x.exe", "#here"].map(file), [None, None, None, None]);
        assert!(is_web("HTTPS://a.b") && is_web("mailto:a@b.c") && !is_web("ftp://a"));
        assert_eq!((unescape("100%"), unescape("%C3%A9")), ("100%".to_string(), "\u{e9}".to_string()));
        assert_eq!((slug("What is `new`, in 2.0?"), line_of("L12-L20"), line_of("Lx")), ("what-is-new-in-20".to_string(), Some(12), None));
    }
}
