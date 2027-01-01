//! Problems of a language server that keeps them until it is asked, as
//! that of Ruby does. Most servers send them by themselves.

use crate::ide::Ide;
use aide_lsp::{Diagnostic, Request};
use serde_json::json;

impl Ide {
    /// Asks for the problems of an open file when its server does not
    /// send them, one request at a time.
    pub(crate) fn request_problems(&mut self, path: &str) {
        let Some(index) = self.editors.find_path(path) else {
            return;
        };
        let Some(language) = self.editors.document(index).and_then(|document| document.language.clone()) else {
            return;
        };

        if !self.lsp.keeps_problems(&language) || !self.lsp.asked_problems.may_ask(path, self.lsp.host_of(&language).to_string().as_str()) {
            return;
        }

        let params = json!({ "textDocument": aide_lsp::text_document(path) });

        if self.lsp_request(index, Request::Problems, params, false).is_some() {
            self.lsp.asked_problems.sent(path);
        }
    }

    pub(crate) fn request_problems_of_open_files(&mut self) {
        for index in self.editors.document_tabs() {
            if let Some(path) = self.editors.document(index).and_then(|document| document.path.clone()) {
                self.request_problems(&path);
            }
        }
    }

    /// Shows the problems that were asked for, unless the file changed
    /// meanwhile: then they are asked for again.
    pub(crate) fn problems_came(&mut self, language: &str, path: &str, items: &[Diagnostic]) {
        match self.lsp.asked_problems.answered(path) {
            true => self.request_problems(path),
            false => self.store_diagnostics(language, path, items),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::lsp_files::tests::{server_with, Project};
    use aide_editor::EditorAction;
    use aide_lsp::{Diagnostic, DiagnosticSeverity, LspPosition, LspRange};
    use aide_process::MockProcessHost;
    use aide_workspace::MemoryFs;
    use serde_json::{json, Value};

    const METHOD: &str = "textDocument/diagnostic";

    fn project(capabilities: Value) -> Project {
        let host = MockProcessHost::new().installed("ruby-lsp").on("ruby-lsp", server_with("ruby-lsp", capabilities));
        let mut project = Project::open(MemoryFs::new().with_file("/w/a.rb", "x = 1\n"), host, "/w/a.rb");
        project.until_ready();
        project
    }

    #[test]
    fn a_server_that_keeps_its_problems_is_asked_when_typing_rests() {
        let mut project = project(json!({ "diagnosticProvider": {} }));
        project.until("the question", |project| project.told(METHOD).len() == 1);
        assert_eq!(project.told(METHOD)[0]["textDocument"]["uri"], json!("file:///w/a.rb"));
        let at = LspPosition { line: 0, character: 0 };
        let problem =
            Diagnostic { range: LspRange { start: at, end: at }, severity: DiagnosticSeverity::Error, message: "no such name".into(), source: String::new() };
        project.ide.problems_came("ruby", "/w/a.rb", &[problem]);
        assert_eq!(project.ide.lsp.diagnostics["/w/a.rb"][0].message, "no such name");
        project.ide.edit(EditorAction::Insert("y".into()));
        project.ide.tick();
        assert_eq!(project.told(METHOD).len(), 1, "not while typing");
        project.clock.advance_ms(1000);
        project.until("the next question", |project| project.told(METHOD).len() == 2);
    }

    #[test]
    fn a_server_that_sends_its_problems_is_not_asked() {
        let mut project = project(json!({}));
        project.look();
        assert!(project.told(METHOD).is_empty());
    }
}
