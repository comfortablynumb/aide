//! While Ctrl (Cmd on macOS) is held, the name under the mouse is shown
//! as a link: a click goes to where it is defined.

use crate::ide::Ide;
use crate::target::Target;
use aide_syntax::name_at;
use aide_text::RopeExt;
use aide_ui::Modifiers;
use std::ops::Range;

#[derive(Debug, Default)]
pub struct LinkState {
    /// Ctrl is held, and nothing else.
    held: bool,
    /// The chars of the name in the active file.
    pub(crate) name: Option<Range<usize>>,
    /// The path or address in a terminal.
    pub(crate) term: Option<crate::term_links::TermLink>,
}

impl LinkState {
    pub fn is_held(&self) -> bool {
        self.held
    }
}

impl Ide {
    pub(crate) fn hold_modifiers(&mut self, modifiers: Modifiers) {
        self.input.link.held = modifiers == Modifiers::CTRL;

        if self.refresh_link() {
            self.request_redraw();
        }
    }

    /// Finds the name under the mouse again; true when what is shown of
    /// it changed.
    pub(crate) fn refresh_link(&mut self) -> bool {
        let now = if self.input.link.held { self.name_under_mouse() } else { None };
        let term = if self.input.link.held { self.term_link() } else { None };
        let changed = now != self.input.link.name || term != self.input.link.term;
        self.input.link.name = now;
        self.input.link.term = term;
        changed
    }

    /// A name in a language whose server can say where it is defined.
    pub(crate) fn name_under_mouse(&self) -> Option<Range<usize>> {
        let position = self.input.pointer.filter(|position| self.target_at(*position) == Some(Target::EditorText))?;
        let document = self.editors.active_document()?;
        let served = document.language.as_deref().and_then(|language| self.languages.support(language)).is_some_and(|support| support.server().is_some());
        let (tree, rope) = (document.tree().filter(|_| served)?, document.rope());
        let corner = self.editor_corner_at(position)?;
        let width = aide_editor::visual_column(&rope.line_text(corner.line), usize::MAX, document.settings.indent_width.max(1));

        // Right of the end of a line there is no name.
        if corner.cell > width {
            return None;
        }

        let bytes = name_at(tree, rope.char_to_byte(self.editor_offset_at(position)?))?;
        (bytes.end <= rope.len_bytes()).then(|| rope.byte_to_char(bytes.start)..rope.byte_to_char(bytes.end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_gfx::Pointer;
    use aide_ui::{InputEvent, Point};
    use aide_workspace::MemoryFs;

    fn over(ide: &mut Ide, column: f32, line: f32) {
        let (text, metrics) = (ide.geometry.editor_text, ide.metrics);
        ide.handle_input(InputEvent::MouseMove { position: Point::new(text.x + (column + 0.4) * metrics.cell, text.y + (line + 0.5) * metrics.line) });
    }

    #[test]
    fn a_name_is_a_link_while_ctrl_is_held() {
        let text = "#include \"a.h\"\nint main(void) { return mean(1); }\n";
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", text).with_file("/w/b.c", "\nint longer_name;\n")));
        ide.open_file("/w/a.c").unwrap();
        ide.paint();
        over(&mut ide, 26.0, 1.0);
        assert_eq!((ide.input.link.name.clone(), ide.pointer_shape()), (None, Pointer::Text));
        ide.handle_input(InputEvent::Modifiers(Modifiers::CTRL));
        assert_eq!((ide.input.link.name.clone(), ide.pointer_shape()), (Some(39..43), Pointer::Hand));
        over(&mut ide, 18.0, 1.0);
        assert_eq!(ide.input.link.name, None, "`return` is no name");
        over(&mut ide, 60.0, 1.0);
        assert_eq!(ide.input.link.name, None, "nothing is there");
        over(&mut ide, 11.0, 0.0);
        assert_eq!(ide.input.link.name, Some(9..14), "the included file");
        ide.handle_input(InputEvent::Modifiers(Modifiers { shift: true, ..Modifiers::CTRL }));
        assert_eq!(ide.input.link.name, None);
        ide.handle_input(InputEvent::Modifiers(Modifiers::CTRL));
        over(&mut ide, 5.0, 1.0);
        ide.open_file("/w/b.c").unwrap();
        ide.paint();
        assert_eq!(ide.input.link.name, Some(5..16), "the name in the file shown now");
        ide.handle_input(InputEvent::Focus(false));
        assert_eq!(ide.input.link.name, None, "another window has the keyboard");
    }

    #[test]
    fn c_and_cpp_share_one_clangd() {
        use aide_process::{MockProcessHost, MockRun};
        let host = std::sync::Arc::new(MockProcessHost::new().installed("clangd").on("clangd", MockRun::ok("")));
        let fs = aide_workspace::MemoryFs::new().with_file("/w/a.c", "int a;").with_file("/w/b.cpp", "int b;");
        let mut services = crate::services::test_services(fs);
        services.processes = host.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.c").unwrap();
        ide.open_file("/w/b.cpp").unwrap();
        assert_eq!(host.displayed_runs().iter().filter(|run| run.starts_with("clangd")).count(), 1);
    }
}
