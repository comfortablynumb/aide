//! Snippets: text with places to fill in, which Tab goes through. The
//! places with the same number are filled in together, with a caret each.
//! Written as in other editors: `$1`, `${2:name}`, `${3|a,b|}`, `$0` for
//! where the caret ends, `$NAME` for a variable, `\$` for the sign.

use crate::editing::{apply_plans, Ctx, SelEdit};
use aide_text::{Change, RopeExt, Selection, SelectionSet};
use std::collections::BTreeMap;
use std::iter::Peekable;
use std::ops::Range;
use std::str::Chars;

#[derive(Debug, Clone, PartialEq)]
enum Part {
    Text(String),
    Stop(usize, Vec<Part>),
}

/// A parsed snippet.
#[derive(Debug, Clone, PartialEq)]
pub struct Snippet(Vec<Part>);

/// The text of a snippet and its places by number, in characters.
#[derive(Default)]
struct Rendered {
    text: String,
    length: usize,
    stops: BTreeMap<usize, Vec<Range<usize>>>,
}

type Source<'a> = Peekable<Chars<'a>>;
type Variables<'a> = dyn Fn(&str) -> Option<String> + 'a;

impl Snippet {
    /// Parses a snippet; `variables` gives the text of the known ones.
    /// Whatever is not well formed is taken as text.
    pub fn parse(body: &str, variables: &Variables) -> Self {
        Self(parse_parts(&mut body.chars().peekable(), variables, false))
    }

    /// The text with every place at its default, for showing it.
    pub fn preview(&self) -> String {
        self.render("", "    ").text
    }

    fn render(&self, indent: &str, unit: &str) -> Rendered {
        let mut defaults = BTreeMap::new();
        collect_defaults(&self.0, &mut defaults);
        let mut rendered = Rendered::default();
        rendered.add(&self.0, &defaults, (indent, unit));
        rendered
    }
}

/// What the places without a text of their own repeat.
fn collect_defaults(parts: &[Part], defaults: &mut BTreeMap<usize, Vec<Part>>) {
    for part in parts {
        if let Part::Stop(number, inner) = part {
            if !inner.is_empty() {
                defaults.entry(*number).or_insert_with(|| inner.clone());
            }

            collect_defaults(inner, defaults);
        }
    }
}

impl Rendered {
    fn add(&mut self, parts: &[Part], defaults: &BTreeMap<usize, Vec<Part>>, (indent, unit): (&str, &str)) {
        for part in parts {
            match part {
                Part::Text(text) => {
                    let text = indented(&text.replace('\t', unit), indent);
                    self.length += text.chars().count();
                    self.text.push_str(&text);
                }
                Part::Stop(number, inner) => {
                    let start = self.length;
                    let own = if inner.is_empty() { defaults.get(number).cloned().unwrap_or_default() } else { inner.clone() };
                    // Without the default at hand a place inside itself ends there.
                    let mut rest = defaults.clone();
                    rest.remove(number);
                    self.add(&own, &rest, (indent, unit));
                    self.stops.entry(*number).or_default().push(start..self.length);
                }
            }
        }
    }
}

/// Puts `indent` before every line but the first; empty lines inside the
/// text stay empty.
fn indented(text: &str, indent: &str) -> String {
    let last = text.matches('\n').count();
    let place = |(index, line): (usize, &str)| if index == 0 || (line.is_empty() && index < last) { line.to_string() } else { format!("{indent}{line}") };
    text.split('\n').enumerate().map(place).collect::<Vec<_>>().join("\n")
}

fn parse_parts(source: &mut Source, variables: &Variables, inside: bool) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();

    while let Some(c) = source.next_if(|c| !(inside && *c == '}')) {
        match (c, source.peek().copied()) {
            ('\\', Some(next)) if matches!(next, '$' | '}' | '\\') => {
                source.next();
                text.push(next);
            }
            ('$', Some(next)) if next == '{' || next == '_' || next.is_ascii_alphanumeric() => {
                parts.push(Part::Text(std::mem::take(&mut text)));
                parts.extend(parse_place(source, variables));
            }
            _ => text.push(c),
        }
    }

    parts.push(Part::Text(text));
    parts.retain(|part| *part != Part::Text(String::new()));
    parts
}

fn take_while(source: &mut Source, wanted: fn(&char) -> bool) -> String {
    std::iter::from_fn(|| source.next_if(wanted)).collect()
}

/// What follows a `$`.
fn parse_place(source: &mut Source, variables: &Variables) -> Vec<Part> {
    let braced = source.next_if_eq(&'{').is_some();
    let number = take_while(source, char::is_ascii_digit);
    let name = if number.is_empty() { take_while(source, |c| c.is_ascii_alphanumeric() || *c == '_') } else { String::new() };
    let mut inner = Vec::new();

    if braced {
        if source.next_if_eq(&':').is_some() {
            inner = parse_parts(source, variables, true);
        } else if source.next_if_eq(&'|').is_some() {
            // Of several choices the first one is offered.
            inner = vec![Part::Text(take_while(source, |c| !matches!(c, ',' | '|')))];
        }

        take_while(source, |c| *c != '}');
        source.next();
    }

    match (number.parse(), variables(&name)) {
        (Ok(number), _) => vec![Part::Stop(number, inner)],
        (Err(_), Some(text)) => vec![Part::Text(text)],
        (Err(_), None) => inner,
    }
}

/// The places of a snippet that is being filled in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tour {
    /// In the order Tab goes through them.
    groups: Vec<Vec<Range<usize>>>,
    at: usize,
}

impl Tour {
    fn holds(&self, offset: usize) -> bool {
        self.groups[self.at].iter().any(|place| place.start <= offset && offset <= place.end)
    }

    /// Keeps the places on their text. False when something else than the
    /// place being filled in was changed, which ends it.
    pub(crate) fn follow(&mut self, changes: &[Change]) -> bool {
        changes.iter().all(|change| {
            let at = self.at;
            let mut groups = self.groups.iter_mut().enumerate();
            groups.all(|(index, group)| group.iter_mut().all(|place| follow_place(place, change, (index == at, index > at))))
        })
    }
}

fn follow_place(place: &mut Range<usize>, change: &Change, (active, later): (bool, bool)) -> bool {
    let (start, old_end, new_end) = (change.start_char, change.old_end_char, change.new_end_char);
    let within = place.start <= start && old_end <= place.end;
    let moved = |offset: usize| offset - old_end + new_end;

    if active && within {
        place.end = moved(place.end);
    } else if old_end <= place.start && (later || start < place.start) {
        *place = moved(place.start)..moved(place.end);
    } else if start < place.end {
        // Places around the active one grow with it.
        if !within {
            return false;
        }

        place.end = moved(place.end);
    }

    true
}

/// Puts a snippet at every selection, in place of the `typed` characters
/// before each caret, and goes to its first place.
pub(crate) fn insert(ctx: &mut Ctx, snippet: &Snippet, typed: usize) -> bool {
    let rope = ctx.doc.rope().clone();
    let unit = ctx.doc.settings.indent_unit();
    let mut placed: Vec<Rendered> = Vec::new();
    let plan = |selection: &Selection| {
        let start = if selection.is_empty() { selection.start().saturating_sub(typed) } else { selection.start() };
        let point = rope.offset_to_point(start);
        let indent: String = rope.line_prefix(point.line, point.column).chars().take_while(|c| c.is_whitespace()).collect();
        let rendered = snippet.render(&indent, &unit);
        let edit = SelEdit::replace(start, selection.end(), rendered.text.clone());
        placed.push(rendered);
        edit
    };
    let plans = ctx.view.selections.items().iter().map(plan).collect();
    ctx.doc.break_undo_group();
    let changed = apply_plans(ctx, plans);
    ctx.doc.break_undo_group();
    let ends: Vec<usize> = ctx.view.selections.items().iter().map(|selection| selection.head).collect();

    if ends.len() == placed.len() {
        start_tour(ctx, &placed, &ends);
    }

    changed
}

fn start_tour(ctx: &mut Ctx, placed: &[Rendered], ends: &[usize]) {
    let mut groups: BTreeMap<usize, Vec<Range<usize>>> = BTreeMap::new();

    for (rendered, end) in placed.iter().zip(ends) {
        let start = end - rendered.length;
        let mut stops = rendered.stops.clone();
        // Without a `$0` the caret ends after the snippet.
        stops.entry(0).or_insert_with(|| std::iter::once(rendered.length..rendered.length).collect());

        for (number, places) in stops {
            // The place where the caret ends comes last.
            let order = if number == 0 { usize::MAX } else { number };
            groups.entry(order).or_default().extend(places.into_iter().map(|place| place.start + start..place.end + start));
        }
    }

    ctx.view.tour = Some(Tour { groups: groups.into_values().collect(), at: 0 });
    show_place(ctx);
}

/// Selects the place that is next to fill in; at the last one the
/// snippet is done.
fn show_place(ctx: &mut Ctx) {
    let Some(tour) = &ctx.view.tour else {
        return;
    };
    let places = tour.groups[tour.at].iter().map(|place| Selection::new(place.start, place.end)).collect();
    let done = tour.at + 1 == tour.groups.len();
    ctx.view.selections = SelectionSet::from_vec(places);

    if done {
        ctx.view.tour = None;
    }

    ctx.view.reveal_cursor(ctx.doc.rope());
}

/// Goes to the next place of the snippet being filled in, or to the one
/// before. False when the caret is not in one.
pub(crate) fn step(ctx: &mut Ctx, forward: bool) -> bool {
    let caret = ctx.view.selections.primary().head;
    let Some(tour) = ctx.view.tour.as_mut().filter(|tour| tour.holds(caret)) else {
        ctx.view.tour = None;
        return false;
    };
    tour.at = if forward { tour.at + 1 } else { tour.at.saturating_sub(1) };
    ctx.doc.break_undo_group();
    show_place(ctx);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{apply_action, Document, DocumentConfig, EditorAction, View};

    fn parse(body: &str) -> Snippet {
        Snippet::parse(body, &|name| (name == "FILE").then(|| "main".to_string()))
    }

    fn selected(document: &Document, view: &View) -> Vec<String> {
        view.selections.items().iter().map(|item| document.rope().slice(item.start()..item.end()).to_string()).collect()
    }

    fn act(document: &mut Document, view: &mut View, action: EditorAction) {
        apply_action(document, view, action);
    }

    fn open(text: &str) -> (Document, View) {
        let document = Document::new(text, DocumentConfig::default());
        let view = View { selections: SelectionSet::single(Selection::cursor(text.chars().count())), ..View::default() };
        (document, view)
    }

    #[test]
    fn the_places_are_written_as_elsewhere() {
        assert_eq!(parse("a ${1:b} $1 ${2|x,y|} \\$3 $FILE ${NONE:d} $ {}").preview(), "a b b x $3 main d $ {}");
        let places: Vec<_> = parse("${1:f(${2:x})}").render("", "").stops.into_values().flatten().collect();
        assert_eq!(places, [0..4, 2..3]);
        assert_eq!(parse("${1:$1} ${2").preview(), " ", "nonsense does no harm");
    }

    #[test]
    fn tab_goes_through_the_places_and_equal_ones_are_filled_together() {
        let (mut document, mut view) = open("    for");
        let snippet = parse("for ${1:i} in $1..${2:n} {\n\t$0\n}");
        act(&mut document, &mut view, EditorAction::InsertSnippet { snippet, typed: 3 });
        assert_eq!(document.buffer().text(), "    for i in i..n {\n        \n    }", "indented like the line it is in");
        assert_eq!(selected(&document, &view), ["i", "i"]);
        act(&mut document, &mut view, EditorAction::Insert("row".into()));
        act(&mut document, &mut view, EditorAction::Tab);
        assert_eq!(selected(&document, &view), ["n"]);
        act(&mut document, &mut view, EditorAction::Insert("9".into()));
        act(&mut document, &mut view, EditorAction::Outdent);
        assert_eq!(selected(&document, &view), ["row", "row"]);
        act(&mut document, &mut view, EditorAction::Tab);
        act(&mut document, &mut view, EditorAction::Tab);
        act(&mut document, &mut view, EditorAction::Insert("x".into()));
        assert_eq!(document.buffer().text(), "    for row in row..9 {\n        x\n    }");
        act(&mut document, &mut view, EditorAction::Tab);
        assert!(document.buffer().text().contains("        x   "), "Tab is Tab again: {}", document.buffer().text());
    }

    #[test]
    fn leaving_the_snippet_ends_it() {
        let (mut document, mut view) = open("");
        let insert = || EditorAction::InsertSnippet { snippet: parse("(${1:a}, ${2:b})"), typed: 0 };
        act(&mut document, &mut view, insert());
        act(&mut document, &mut view, EditorAction::CollapseSelections);
        assert!(view.tour.is_none(), "Escape");
        act(&mut document, &mut view, EditorAction::Undo);
        act(&mut document, &mut view, insert());
        act(&mut document, &mut view, EditorAction::SetCursor { offset: 0, extend: false });
        act(&mut document, &mut view, EditorAction::Tab);
        assert_eq!((document.buffer().text().as_str(), view.tour.is_none()), ("    (a, b)", true));
        let (mut document, mut view) = open("");
        act(&mut document, &mut view, insert());
        act(&mut document, &mut view, EditorAction::Undo);
        assert_eq!((document.buffer().text().as_str(), view.tour.is_none()), ("", true));
    }
}
