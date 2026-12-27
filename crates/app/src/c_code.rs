//! The two halves of a C or C++ module: going from a header to its source
//! file and back, and (in C) writing the declaration or the definition that a
//! function lacks. Files are read when asked for; nothing is kept.

use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem};
use crate::run::Location;
use aide_lang_c::{new_pair, outline, Function, Outline};
use aide_syntax::parse_rope;
use aide_text::{Edit, Rope, RopeExt};
use aide_workspace::{extension_of, file_name_of, parent_of};

const HEADERS: [&str; 5] = ["h", "hpp", "hh", "hxx", "h++"];
const SOURCES: [&str; 6] = ["c", "cpp", "cc", "cxx", "c++", "m"];
/// Longer files are left alone.
const LARGEST: usize = 4 * 1024 * 1024;

/// Text to put into a file.
#[derive(Debug, PartialEq, Eq)]
struct Insertion {
    path: String,
    /// The 0-based line it goes behind; `None`: the beginning of the file.
    after: Option<usize>,
    text: String,
    /// Which line of `text` is the one to look at.
    look_at: usize,
}

fn stem_of(path: &str) -> &str {
    let name = file_name_of(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn is_one_of(path: &str, kinds: &[&str]) -> bool {
    kinds.contains(&extension_of(path).as_str())
}

/// How well `path` fits a file in `folder`: the same folder, then the
/// same folder names at the end (`include/net` and `src/net`), then the
/// closest one.
fn fitness(folder: &str, path: &str) -> (bool, usize, usize) {
    let other = parent_of(path).unwrap_or_default();
    let ending = folder.rsplit('/').zip(other.rsplit('/')).take_while(|(a, b)| a == b).count();
    let beginning = folder.split('/').zip(other.split('/')).take_while(|(a, b)| a == b).count();
    (folder == other, ending, beginning)
}

fn last_line_with_text(rope: &Rope) -> Option<usize> {
    (0..rope.line_count()).rev().find(|line| !rope.line_text(*line).trim().is_empty())
}

/// Where a declaration goes: behind its neighbour, the last function, or
/// into the still empty header.
fn place_declaration(function: &Function, (source, header, rope): (&Outline, &Outline, &Rope)) -> (Option<usize>, String) {
    let text = function.declaration();
    let is_blank = |line: usize| line < rope.line_count() && rope.line_text(line).trim().is_empty();

    if let Some(known) = source.neighbour(function, header).or(header.functions.last()) {
        // As far apart as the others are.
        let gap = if is_blank(known.end_row + 1) { "\n\n" } else { "\n" };
        return (Some(known.end_row), format!("{gap}{text}"));
    }

    match header.guard_end.and_then(|end| end.checked_sub(1)) {
        Some(before) if is_blank(before) => (Some(before), format!("\n{text}\n")),
        Some(before) => (Some(before), format!("\n\n{text}\n")),
        None => behind(last_line_with_text(rope), text),
    }
}

/// `text` behind a line, with an empty one between, or at the beginning.
fn behind(line: Option<usize>, text: String) -> (Option<usize>, String) {
    match line {
        Some(line) => (Some(line), format!("\n\n{text}")),
        None => (None, format!("{text}\n\n")),
    }
}

impl Ide {
    /// The text of a file, as it is in its tab or on disk.
    fn text_of(&self, path: &str) -> Option<Rope> {
        let rope = self.rope_of(path).cloned().or_else(|| self.services.fs.read_to_string(path).ok().map(|text| Rope::from_str(&text)))?;
        (rope.len_bytes() <= LARGEST).then_some(rope)
    }

    fn c_outline(&self, path: &str) -> Option<(Outline, Rope)> {
        let language = self.language_of(path).map(|config| config.name()).filter(|name| ["c", "cpp"].contains(name))?;
        let (grammar, rope) = (self.languages.grammar(language)?, self.text_of(path)?);
        let tree = parse_rope(&grammar, &rope, None)?;
        Some((outline(&tree, &rope), rope))
    }

    /// The source file of a header, or the header of a source file.
    pub(crate) fn other_half(&self, path: &str) -> Result<String, String> {
        let (wanted, what): (&[&str], _) = match (is_one_of(path, &HEADERS), is_one_of(path, &SOURCES)) {
            (true, _) => (&SOURCES, "source file"),
            (_, true) => (&HEADERS, "header"),
            _ => return Err("this is neither a C header nor a C source file".to_string()),
        };
        let folder = parent_of(path).unwrap_or_default();
        let fits = |file: &&str| stem_of(file) == stem_of(path) && is_one_of(file, wanted);
        let known: Vec<&str> = self.workspace.iter().flat_map(|workspace| workspace.index.files().filter(fits)).collect();
        let here = if known.len() > 1 { self.c_outline(path).map(|(here, _)| here) } else { None };
        // Of several files with that name, the one with the same functions.
        let shared = |file: &str| here.as_ref().zip(self.c_outline(file)).map_or(0, |(here, (there, _))| here.shared_with(&there));
        let indexed = known.into_iter().max_by_key(|file| (shared(file), fitness(folder, file)));
        // A file from outside the project has its other half beside it.
        let beside = || wanted.iter().map(|kind| format!("{folder}/{}.{kind}", stem_of(path))).find(|file| self.services.fs.is_file(file));
        indexed.map(str::to_string).or_else(beside).ok_or_else(|| format!("{} has no {what}", file_name_of(path)))
    }

    /// Goes from a header to its source file, or back; to the function at
    /// the caret when the other file has it.
    pub fn switch_header_source(&mut self) -> Result<String, String> {
        let path = self.editors.active_document().and_then(|document| document.path.clone()).ok_or("no file is open")?;
        let (other, row) = (self.other_half(&path)?, self.caret_line());
        let place = self.c_outline(&path).and_then(|(here, _)| {
            let function = here.at(row)?;
            Some(self.c_outline(&other)?.0.find(&function.name, !function.has_body)?.name_at)
        });

        match place {
            Some((row, column)) => self.open_location(&Location { path: other.clone(), line: row + 1, column: column + 1 }),
            None => self.open_file(&other).map(|_| ()),
        }
        .map_err(|error| error.to_string())?;
        Ok(other)
    }

    /// A language server that has not read all files knows only the
    /// declaration of a function. The definition is in the same file or in
    /// the other half, unless the question came from there.
    pub(crate) fn past_declaration(&self, found: Location) -> Location {
        let definition = || {
            let (here, _) = self.c_outline(&found.path)?;
            let name = &here.at(found.line.checked_sub(1)?).filter(|function| !function.has_body)?.name;
            let inside = |path: &str, outline: &Outline| outline.find(name, true).map(|function| (path.to_string(), function.clone()));
            let (path, function) = inside(&found.path, &here).or_else(|| {
                let other = self.other_half(&found.path).ok()?;
                inside(&other, &self.c_outline(&other)?.0)
            })?;
            let asked_there =
                self.editors.active_document().is_some_and(|document| document.path.as_deref() == Some(&path)) && self.caret_line() == function.name_at.0;
            (!asked_there).then(|| Location { path, line: function.name_at.0 + 1, column: function.name_at.1 + 1 })
        };
        definition().unwrap_or(found)
    }

    /// The function at the caret, with the file it is in.
    fn c_function_here(&self) -> Result<(String, Outline, Function), String> {
        let path = self.editors.active_document().and_then(|document| document.path.clone()).ok_or("no file is open")?;
        let is_c = self.language_of(&path).is_some_and(|config| config.name() == "c");
        let (here, _) = self.c_outline(&path).filter(|_| is_c).ok_or("this is not a C file")?;
        let function = here.at(self.caret_line()).cloned().ok_or("the caret is on no C function")?;
        Ok((path, here, function))
    }

    fn plan_definition(&self) -> Result<Insertion, String> {
        let (path, here, function) = self.c_function_here()?;

        if function.has_body {
            return Err(format!("{} is defined here already", function.name));
        }

        let target = if is_one_of(&path, &HEADERS) { self.other_half(&path)? } else { path };
        let (there, rope) = self.c_outline(&target).ok_or_else(|| format!("{} is no C file that can be read", file_name_of(&target)))?;

        if there.find(&function.name, true).is_some() {
            return Err(format!("{} is defined in {} already", function.name, file_name_of(&target)));
        }

        let below = there.functions.iter().find(|known| known.has_body).is_some_and(|known| known.brace_below);
        let line = here.neighbour(&function, &there).map(|known| known.end_row).or_else(|| last_line_with_text(&rope));
        let (after, text) = behind(line, function.definition(&self.c_indent(), below));
        let look_at = function.rows_before_body(below) + if after.is_some() { 2 } else { 0 };
        Ok(Insertion { path: target, after, text, look_at })
    }

    /// One level of indentation in the file at hand.
    fn c_indent(&self) -> String {
        self.editors.active_document().map(|document| document.settings.indent_unit()).unwrap_or_default()
    }

    fn plan_declaration(&self) -> Result<Insertion, String> {
        let (path, here, function) = self.c_function_here()?;

        if !function.has_body || is_one_of(&path, &HEADERS) {
            return Err(format!("{} is declared here already", function.name));
        }

        if function.name == "main" {
            return Err("main needs no declaration".to_string());
        }

        // Nobody else sees a static function: it is declared above.
        let target = if function.is_static { path } else { self.other_half(&path)? };
        let (there, rope) = self.c_outline(&target).ok_or_else(|| format!("{} is no C file that can be read", file_name_of(&target)))?;

        if there.find(&function.name, false).is_some() {
            return Err(format!("{} is declared in {} already", function.name, file_name_of(&target)));
        }

        let (after, text) = match function.is_static {
            true => behind(there.last_include, function.declaration()),
            false => place_declaration(&function, (&here, &there, &rope)),
        };
        Ok(Insertion { path: target, after, text, look_at: 0 })
    }

    /// Puts the text into its file, which is opened but not shown.
    fn insert(&mut self, insertion: &Insertion) -> Result<(), String> {
        let (active, split) = (self.editors.active, self.editors.split);
        let index = self.open_file(&insertion.path).map_err(|error| error.to_string())?;
        self.editors.active = active.or(Some(index));
        self.editors.split = split;
        let rope = self.editors.document(index).ok_or("the file could not be opened")?.rope();
        let at = insertion.after.map_or(0, |line| rope.line_end(line));
        self.apply_edits_to_tab(index, vec![Edit::insert(at, &insertion.text)]).map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Writes the definition of the function declared at the caret, and
    /// goes into its body. Returns where that is.
    pub fn create_definition(&mut self) -> Result<Location, String> {
        let insertion = self.plan_definition()?;
        self.insert(&insertion)?;
        let line = insertion.after.unwrap_or(0) + insertion.look_at + 1;
        let place = Location { path: insertion.path, line, column: usize::MAX };
        self.open_location(&place).map_err(|error| error.to_string())?;
        self.set_status(format!("Defined in {}", file_name_of(&place.path)));
        Ok(place)
    }

    /// Declares the function defined at the caret in the header, or a
    /// static one further up. Returns the file.
    pub fn create_declaration(&mut self) -> Result<String, String> {
        let insertion = self.plan_declaration()?;
        self.insert(&insertion)?;
        self.set_status(format!("Declared in {}", file_name_of(&insertion.path)));
        Ok(insertion.path)
    }

    /// What Alt+Enter offers here besides the language server.
    pub(crate) fn c_fixes(&self) -> Vec<PopupItem> {
        let item = |plan: Result<Insertion, String>, (label, command): (&str, &str)| {
            let detail = file_name_of(&plan.ok()?.path).to_string();
            Some(PopupItem { label: label.to_string(), detail, action: PopupAction::RunCommand(command.to_string()) })
        };
        let definition = item(self.plan_definition(), ("Create definition", "c.create_definition"));
        definition.into_iter().chain(item(self.plan_declaration(), ("Create declaration", "c.create_declaration"))).collect()
    }

    /// Creates `name.h` and `name.c` in the selected folder of the tree.
    pub fn create_c_pair(&mut self, name: &str) -> Result<(String, String), String> {
        let name = name.trim().trim_end_matches(".c").trim_end_matches(".h");
        let folder = self.tree_folder()?;
        let (header, source) = (self.new_path(&folder, &format!("{name}.h"))?, self.new_path(&folder, &format!("{name}.c"))?);
        let (header_text, source_text) = new_pair(stem_of(&header));
        self.write_new_file(&header, &header_text)?;
        self.write_new_file(&source, &source_text)?;

        for path in [&source, &header] {
            self.open_file(path).map_err(|error| error.to_string())?;
        }

        Ok((header, source))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    const HEADER: &str = "#ifndef STATS_H\n#define STATS_H\n\nint first(void);\nint second(int, int);\n\n#endif\n";
    const SOURCE: &str = "#include \"stats.h\"\n\nint first(void) {\n    return 1;\n}\n\nstatic int hidden(void) {\n    return 2;\n}\n\nlong third(void) {\n    return hidden();\n}\n";

    fn ide() -> Ide {
        let fs = MemoryFs::new()
            .with_file("/w/include/stats.h", HEADER)
            .with_file("/w/src/stats.c", SOURCE)
            .with_file("/w/old/stats.c", "")
            .with_file("/w/main.c", "");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.tick();
        ide
    }

    fn at(ide: &mut Ide, path: &str, line: usize) {
        ide.open_location(&Location { path: path.into(), line, column: 5 }).unwrap();
    }

    fn text(ide: &Ide, path: &str) -> String {
        ide.rope_of(path).unwrap().to_string()
    }

    fn place(ide: &Ide) -> (String, usize) {
        (ide.editors.active_document().unwrap().path.clone().unwrap(), ide.caret_line() + 1)
    }

    #[test]
    fn a_header_and_its_source_file_lead_to_each_other() {
        assert!(fitness("/w/include/net", "/w/src/net/a.c") > fitness("/w/include/net", "/w/include/a.c"));
        let mut ide = ide();
        at(&mut ide, "/w/src/stats.c", 3);
        ide.switch_header_source().unwrap();
        assert_eq!(place(&ide), ("/w/include/stats.h".to_string(), 4));
        at(&mut ide, "/w/main.c", 1);
        assert_eq!(ide.switch_header_source().unwrap_err(), "main.c has no header");
    }

    #[test]
    fn a_method_leads_to_its_definition_in_the_source_file() {
        let header = "namespace app {\nclass Shape {\n    int area() const;\n};\n}\n";
        let fs =
            MemoryFs::new().with_file("/w/shape.h", header).with_file("/w/shape.cpp", "#include \"shape.h\"\nint app::Shape::area() const { return 1; }\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.tick();
        at(&mut ide, "/w/shape.h", 3);
        assert_eq!(ide.editors.active_document().unwrap().language.as_deref(), Some("cpp"));
        assert!(ide.c_fixes().is_empty(), "writing the other half is for C");
        ide.switch_header_source().unwrap();
        assert_eq!(place(&ide), ("/w/shape.cpp".to_string(), 2));
        at(&mut ide, "/w/shape.cpp", 1);
        let found = ide.past_declaration(Location { path: "/w/shape.h".into(), line: 3, column: 9 });
        assert_eq!((found.path.as_str(), found.line, found.column), ("/w/shape.cpp", 2, 17));
    }

    #[test]
    fn a_declared_function_gets_its_definition() {
        let mut ide = ide();
        ide.open_folder("/w").unwrap();
        at(&mut ide, "/w/include/stats.h", 5);
        assert_eq!(ide.c_fixes()[0].label, "Create definition");
        ide.create_definition().unwrap();
        assert!(text(&ide, "/w/src/stats.c").contains("}\n\nint second(int arg1, int arg2) {\n    return 0;\n}\n\nstatic int hidden"));
        assert_eq!(place(&ide), ("/w/src/stats.c".to_string(), 8));
        at(&mut ide, "/w/include/stats.h", 5);
        assert!(ide.create_definition().unwrap_err().contains("defined in stats.c already"));
        assert!(ide.c_fixes().is_empty());
        at(&mut ide, "/w/include/stats.h", 1);
        assert!(ide.create_definition().is_err());
    }

    #[test]
    fn a_defined_function_gets_its_declaration() {
        let mut ide = ide();
        at(&mut ide, "/w/src/stats.c", 11);
        assert_eq!(ide.create_declaration().unwrap(), "/w/include/stats.h");
        assert_eq!(text(&ide, "/w/include/stats.h"), HEADER.replace("first(void);\n", "first(void);\nlong third(void);\n"));
        assert_eq!(place(&ide).0, "/w/src/stats.c", "the file at hand stays in view");
        at(&mut ide, "/w/src/stats.c", 7);
        ide.create_declaration().unwrap();
        assert!(text(&ide, "/w/src/stats.c").starts_with("#include \"stats.h\"\n\nstatic int hidden(void);\n\nint first"));
    }

    #[test]
    fn a_declaration_leads_on_to_the_definition() {
        let mut ide = ide();
        at(&mut ide, "/w/main.c", 1);
        let declared = Location { path: "/w/include/stats.h".into(), line: 4, column: 5 };
        let found = ide.past_declaration(declared.clone());
        assert_eq!((found.path.as_str(), found.line, found.column), ("/w/src/stats.c", 3, 5));
        at(&mut ide, "/w/src/stats.c", 3);
        assert_eq!(ide.past_declaration(declared.clone()), declared, "from the definition it goes to the declaration");
    }

    #[test]
    fn a_new_pair_can_be_filled_at_once() {
        let mut ide = ide();
        ide.tree.selected = Some("/w/src".into());
        assert_eq!(ide.create_c_pair("list.c").unwrap(), ("/w/src/list.h".to_string(), "/w/src/list.c".to_string()));
        assert!(ide.create_c_pair("list").is_err());
        let index = ide.editors.find_path("/w/src/list.c").unwrap();
        ide.apply_edits_to_tab(index, vec![Edit::insert(17, "\n\nint size(void) { return 0; }")]).unwrap();
        at(&mut ide, "/w/src/list.c", 3);
        ide.create_declaration().unwrap();
        assert_eq!(text(&ide, "/w/src/list.h"), "#ifndef LIST_H\n#define LIST_H\n\nint size(void);\n\n#endif\n");
    }
}
