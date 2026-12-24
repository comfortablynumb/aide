//! A profile: the functions, and the tree of calls with the time spent
//! in each.

use serde::Serialize;
use std::collections::HashMap;

/// A function, as far as the profiler knew it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize)]
pub struct Function {
    pub name: String,
    pub file: Option<String>,
    /// The first line of it that was seen, 1-based.
    pub line: Option<usize>,
}

impl Function {
    /// The hash that the compiler puts behind a Rust name says nothing.
    pub fn new(name: &str) -> Self {
        let hash = |rest: &&str| rest.len() == 17 && rest.starts_with('h') && rest[1..].bytes().all(|byte| byte.is_ascii_hexdigit());
        let bare = name.rsplit_once("::").filter(|(_, rest)| hash(rest)).map_or(name, |(bare, _)| bare);
        Self { name: bare.trim().to_string(), file: None, line: None }
    }

    pub fn at(self, file: &str, line: usize) -> Self {
        Self { file: Some(aide_workspace::normalize_path(file)), line: (line > 0).then_some(line), ..self }
    }
}

/// A function called by its parent; times are in microseconds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    pub function: usize,
    pub parent: Option<usize>,
    /// The functions it called, the one that took longest first.
    pub children: Vec<usize>,
    /// Spent in the function itself, and with all it called.
    pub own: u64,
    pub total: u64,
}

/// What a function took wherever it was called from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hot {
    pub function: usize,
    pub own: u64,
    pub total: u64,
}

/// The first node stands for the whole program.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    pub functions: Vec<Function>,
    pub nodes: Vec<Node>,
}

impl Profile {
    /// All the time that was measured.
    pub fn total(&self) -> u64 {
        self.nodes.first().map_or(0, |node| node.total)
    }

    pub fn function(&self, node: usize) -> &Function {
        &self.functions[self.nodes[node].function]
    }

    /// The nodes from the first one to `node`.
    pub fn path(&self, node: usize) -> Vec<usize> {
        let mut path: Vec<usize> = std::iter::successors(Some(node), |node| self.nodes[*node].parent).collect();
        path.reverse();
        path
    }

    /// The functions by the time spent in themselves. A function that
    /// calls itself counts once.
    pub fn hot(&self) -> Vec<Hot> {
        let mut found: Vec<Hot> = (0..self.functions.len()).map(|function| Hot { function, own: 0, total: 0 }).collect();
        // Functions on the way to the node being looked at.
        let mut open = vec![0usize; self.functions.len()];
        let mut stack = vec![(0, false)];

        while let Some((node, leaving)) = stack.pop() {
            let Some(Node { function, children, own, total, .. }) = self.nodes.get(node) else {
                break;
            };

            if leaving {
                open[*function] -= 1;
                continue;
            }

            found[*function].own += own;
            found[*function].total += if open[*function] == 0 { *total } else { 0 };
            open[*function] += 1;
            stack.push((node, true));
            stack.extend(children.iter().map(|child| (*child, false)));
        }

        // The first function is the program.
        let mut found: Vec<Hot> = found.into_iter().skip(1).filter(|hot| hot.total > 0).collect();
        found.sort_by_key(|hot| std::cmp::Reverse((hot.own, hot.total)));
        found
    }
}

/// Puts a profile together from stacks.
pub struct Recorder {
    profile: Profile,
    /// Functions by name and file: samples in other lines of one are the
    /// same function.
    functions: HashMap<(String, Option<String>), usize>,
    /// The node of a function below a node.
    calls: HashMap<(usize, usize), usize>,
}

impl Recorder {
    pub fn new(program: &str) -> Self {
        let whole = Function { name: program.to_string(), ..Function::default() };
        let profile = Profile { functions: vec![whole], nodes: vec![Node::default()] };
        Self { profile, functions: HashMap::new(), calls: HashMap::new() }
    }

    /// Adds `time` spent at the end of `stack`, whose first function
    /// called the others.
    pub fn add<'a>(&mut self, stack: impl IntoIterator<Item = &'a Function>, time: u64) {
        let mut node = 0;
        self.profile.nodes[0].total += time;

        for function in stack {
            node = self.call(node, function);
            self.profile.nodes[node].total += time;
        }

        self.profile.nodes[node].own += time;
    }

    fn number_of(&mut self, function: &Function) -> usize {
        let key = (function.name.clone(), function.file.clone());

        if let Some(known) = self.functions.get(&key) {
            let first = &mut self.profile.functions[*known].line;
            *first = first.iter().copied().chain(function.line).min();
            return *known;
        }

        self.profile.functions.push(function.clone());
        self.functions.insert(key, self.profile.functions.len() - 1);
        self.profile.functions.len() - 1
    }

    fn call(&mut self, parent: usize, function: &Function) -> usize {
        let function = self.number_of(function);

        if let Some(known) = self.calls.get(&(parent, function)) {
            return *known;
        }

        let node = self.profile.nodes.len();
        self.profile.nodes.push(Node { function, parent: Some(parent), ..Node::default() });
        self.profile.nodes[parent].children.push(node);
        self.calls.insert((parent, function), node);
        node
    }

    /// The profile; an error when nothing was measured.
    pub fn finish(mut self) -> Result<Profile, String> {
        if self.profile.total() == 0 {
            return Err("nothing was measured: the program ended at once, or it only waited".to_string());
        }

        let totals: Vec<u64> = self.profile.nodes.iter().map(|node| node.total).collect();
        self.profile.nodes.iter_mut().for_each(|node| node.children.sort_by_key(|child| std::cmp::Reverse(totals[*child])));
        Ok(self.profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacks_become_a_tree_and_a_list() {
        let [main, work, step] = ["main", "work", "step"].map(Function::new);
        let mut recorder = Recorder::new("app");
        recorder.add([&main, &step], 5);
        recorder.add([&main, &work, &step], 20);
        recorder.add([&main, &work, &work, &step], 10);
        recorder.add([&main], 1);
        let profile = recorder.finish().unwrap();
        assert_eq!((profile.total(), profile.nodes.len()), (36, 7));
        let main = &profile.nodes[profile.nodes[0].children[0]];
        assert_eq!((main.own, main.total, profile.function(main.children[0]).name.as_str()), (1, 36, "work"), "the longest call first");
        let hot: Vec<(&str, u64, u64)> = profile.hot().iter().map(|hot| (profile.functions[hot.function].name.as_str(), hot.own, hot.total)).collect();
        assert_eq!(hot, [("step", 35, 35), ("main", 1, 36), ("work", 0, 30)], "what calls itself counts once");
        assert_eq!(profile.path(3).len(), 3);
        assert!(Recorder::new("app").finish().is_err());
        let mut lines = Recorder::new("app");
        [9, 4, 7].iter().for_each(|line| lines.add([&Function::new("f").at("/a.rs", *line)], 1));
        assert_eq!(lines.finish().unwrap().functions[1..], [Function::new("f").at("/a.rs", 4)], "one function, whichever line was seen");
    }

    #[test]
    fn names_lose_the_hash_of_the_compiler() {
        assert_eq!(Function::new("app::work::h0123456789abcdef").name, "app::work");
        assert_eq!(Function::new("app::work::help").name, "app::work::help");
        assert_eq!(Function::new("f").at("C:\\w\\a.rs", 0), Function { name: "f".into(), file: Some("C:/w/a.rs".into()), line: None });
    }
}
