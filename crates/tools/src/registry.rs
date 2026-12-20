use crate::catalog::{matches_words, query_words, toolset_of, Catalog};
use crate::error::ToolError;
use crate::spec::{ToolInfo, ToolSpec, ToolsetInfo};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Polled on the UI thread until it yields the tool's result.
pub type Waiter<C> = Box<dyn FnMut(&mut C) -> Option<Result<Value, ToolError>>>;

/// A tool either finishes at once or waits for something (a build, a
/// debugger stop, diagnostics) without blocking the UI thread.
pub enum Outcome<C> {
    Done(Value),
    Wait(Waiter<C>),
}

type Handler<C> = Box<dyn Fn(&mut C, Value) -> Result<Outcome<C>, ToolError>>;

struct Tool<C> {
    info: ToolInfo,
    handler: Handler<C>,
}

/// All tools of the IDE, grouped in toolsets. `C` is the IDE state.
pub struct Registry<C> {
    toolsets: BTreeMap<String, String>,
    tools: BTreeMap<String, Tool<C>>,
}

impl<C> Default for Registry<C> {
    fn default() -> Self {
        Self { toolsets: BTreeMap::new(), tools: BTreeMap::new() }
    }
}

impl<C: 'static> Registry<C> {
    /// Declares a toolset with its one-line description.
    pub fn toolset(&mut self, name: &str, description: &str) {
        self.toolsets.insert(name.to_string(), description.to_string());
    }

    /// Registers a tool that completes immediately.
    pub fn add<A, R, F>(&mut self, spec: ToolSpec, handler: F)
    where
        A: DeserializeOwned + JsonSchema + 'static,
        R: Serialize,
        F: Fn(&mut C, A) -> Result<R, ToolError> + 'static,
    {
        self.add_outcome(spec, move |ctx, args: A| {
            let result = handler(ctx, args)?;
            serde_json::to_value(result).map(Outcome::Done).map_err(ToolError::failed)
        });
    }

    /// Registers a tool that may return a [`Waiter`].
    pub fn add_outcome<A, F>(&mut self, spec: ToolSpec, handler: F)
    where
        A: DeserializeOwned + JsonSchema + 'static,
        F: Fn(&mut C, A) -> Result<Outcome<C>, ToolError> + 'static,
    {
        let name = spec.name.clone();
        let tool_name = name.clone();
        let input_schema = schema_of::<A>();
        let known = argument_names(&input_schema);
        let wrapped: Handler<C> = Box::new(move |ctx, raw| {
            reject_unknown(&tool_name, &raw, known.as_deref())?;
            let args = parse_arguments::<A>(&tool_name, raw)?;
            handler(ctx, args)
        });
        let info = ToolInfo { name: name.clone(), title: spec.title, description: spec.description, level: spec.level, input_schema };
        self.tools.insert(name, Tool { info, handler: wrapped });
    }

    pub fn call(&self, ctx: &mut C, name: &str, arguments: Value) -> Result<Outcome<C>, ToolError> {
        let tool = self.tools.get(name).ok_or_else(|| ToolError::UnknownTool(name.to_string()))?;
        (tool.handler)(ctx, arguments)
    }

    pub fn get(&self, name: &str) -> Option<&ToolInfo> {
        self.tools.get(name).map(|tool| &tool.info)
    }

    pub fn len(&self) -> usize {
        self.tools.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    pub fn toolsets(&self) -> Vec<ToolsetInfo> {
        self.toolsets
            .iter()
            .map(|(name, description)| ToolsetInfo { name: name.clone(), description: description.clone(), tool_count: self.tools_in(name).count() })
            .collect()
    }

    /// Tools of one toolset, in name order.
    pub fn tools_in<'a>(&'a self, toolset: &'a str) -> impl Iterator<Item = &'a ToolInfo> + 'a {
        self.tools.values().map(|tool| &tool.info).filter(move |info| toolset_of(&info.name) == toolset)
    }

    pub fn all(&self) -> impl Iterator<Item = &ToolInfo> {
        self.tools.values().map(|tool| &tool.info)
    }

    /// Tools that appear in the command palette.
    pub fn commands(&self) -> impl Iterator<Item = &ToolInfo> {
        self.all().filter(|info| info.title.is_some())
    }

    /// Keyword search over names, titles and descriptions; every word must match.
    pub fn search(&self, query: &str) -> Vec<&ToolInfo> {
        let words = query_words(query);
        self.all().filter(|info| matches_words(info, &words)).collect()
    }

    /// A thread-safe snapshot of the toolsets and tools.
    pub fn catalog(&self) -> Catalog {
        Catalog { toolsets: self.toolsets(), tools: self.all().cloned().collect() }
    }

    /// Tools whose toolset was never declared; a CI check keeps this empty.
    pub fn undeclared(&self) -> Vec<&str> {
        self.tools.keys().filter(|name| !self.toolsets.contains_key(toolset_of(name))).map(String::as_str).collect()
    }
}

fn parse_arguments<A: DeserializeOwned>(tool: &str, raw: Value) -> Result<A, ToolError> {
    let raw = if raw.is_null() { Value::Object(Default::default()) } else { raw };
    serde_json::from_value(raw).map_err(|error| ToolError::InvalidArguments { tool: tool.to_string(), reason: error.to_string() })
}

/// Argument names a tool's schema declares; `None` when it is not a plain
/// object, in which case nothing is checked.
fn argument_names(schema: &Value) -> Option<Vec<String>> {
    let object = schema.as_object()?;

    if ["oneOf", "anyOf", "allOf", "$ref", "additionalProperties"].iter().any(|key| object.contains_key(*key)) {
        return None;
    }

    let properties = object.get("properties").and_then(Value::as_object);
    Some(properties.map(|properties| properties.keys().cloned().collect()).unwrap_or_default())
}

/// A misspelt optional argument would otherwise be dropped and the tool
/// would run with its default, which is not what the caller asked for.
fn reject_unknown(tool: &str, raw: &Value, known: Option<&[String]>) -> Result<(), ToolError> {
    let (Some(given), Some(known)) = (raw.as_object(), known) else {
        return Ok(());
    };

    let Some(stray) = given.keys().find(|name| !known.contains(name)) else {
        return Ok(());
    };

    let expected = if known.is_empty() { "it takes no arguments".to_string() } else { format!("it takes: {}", known.join(", ")) };
    Err(ToolError::InvalidArguments { tool: tool.to_string(), reason: format!("unknown argument `{stray}`; {expected}") })
}

fn schema_of<A: JsonSchema>() -> Value {
    let mut schema = serde_json::to_value(schemars::schema_for!(A)).unwrap_or(Value::Null);

    if let Some(object) = schema.as_object_mut() {
        object.remove("$schema");
        object.remove("title");
        object.entry("type").or_insert(Value::String("object".into()));
    }

    schema
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Level, NoArgs};
    use serde::Deserialize;

    #[derive(Default)]
    struct Counter {
        value: i64,
    }

    #[derive(Deserialize, JsonSchema)]
    struct AddArgs {
        /// Amount to add.
        amount: i64,
    }

    fn registry() -> Registry<Counter> {
        let mut registry = Registry::default();
        registry.toolset("counter", "A counter.");
        registry.add(ToolSpec::new("counter.add", Level::Edit, "Adds to the counter."), |c: &mut Counter, a: AddArgs| {
            c.value += a.amount;
            Ok(c.value)
        });
        registry.add(ToolSpec::new("counter.reset", Level::Edit, "Resets it.").command("Reset Counter"), |c: &mut Counter, _: NoArgs| {
            c.value = 0;
            Ok(())
        });
        registry
    }

    fn done(outcome: Result<Outcome<Counter>, ToolError>) -> Value {
        match outcome {
            Ok(Outcome::Done(value)) => value,
            _ => panic!("expected an immediate result"),
        }
    }

    #[test]
    fn calls_tools_with_typed_arguments() {
        let registry = registry();
        let mut counter = Counter::default();
        assert_eq!(done(registry.call(&mut counter, "counter.add", serde_json::json!({ "amount": 5 }))), 5);
        assert_eq!(done(registry.call(&mut counter, "counter.reset", Value::Null)), Value::Null);
        assert_eq!(counter.value, 0);
    }

    #[test]
    fn reports_unknown_tools_and_bad_arguments() {
        let registry = registry();
        let mut counter = Counter::default();
        assert!(matches!(registry.call(&mut counter, "counter.nope", Value::Null), Err(ToolError::UnknownTool(_))));
        let error = registry.call(&mut counter, "counter.add", serde_json::json!({ "amount": "x" })).err().unwrap();
        assert!(matches!(error, ToolError::InvalidArguments { .. }));
        let stray = registry.call(&mut counter, "counter.add", serde_json::json!({ "amount": 1, "amout": 2 })).err().unwrap();
        assert_eq!(stray.to_string(), "invalid arguments for `counter.add`: unknown argument `amout`; it takes: amount");
        let none = registry.call(&mut counter, "counter.reset", serde_json::json!({ "now": true })).err().unwrap();
        assert!(none.to_string().ends_with("it takes no arguments"));
        assert_eq!(counter.value, 0);
    }

    #[test]
    fn generates_schema_from_rust_types() {
        let registry = registry();
        let schema = &registry.get("counter.add").unwrap().input_schema;
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["properties"]["amount"]["description"], "Amount to add.");
        assert_eq!(schema["required"][0], "amount");
    }

    #[test]
    fn lists_searches_and_checks_toolsets() {
        let mut registry = registry();
        assert_eq!(registry.toolsets()[0].tool_count, 2);
        assert_eq!(registry.commands().count(), 1);
        assert_eq!(registry.search("reset counter").len(), 1);
        assert!(registry.undeclared().is_empty());
        registry.add(ToolSpec::new("stray.tool", Level::Read, "x"), |_: &mut Counter, _: NoArgs| Ok(()));
        assert_eq!(registry.undeclared(), vec!["stray.tool"]);
    }

    #[test]
    fn waiting_tools_are_polled() {
        let mut registry: Registry<Counter> = Registry::default();
        registry.add_outcome(ToolSpec::new("counter.wait", Level::Read, "Waits for 3."), |_, _: NoArgs| {
            Ok(Outcome::Wait(Box::new(|c: &mut Counter| (c.value >= 3).then(|| Ok(Value::from(c.value))))))
        });
        let mut counter = Counter::default();
        let Ok(Outcome::Wait(mut waiter)) = registry.call(&mut counter, "counter.wait", Value::Null) else {
            panic!("expected a waiter");
        };
        assert!(waiter(&mut counter).is_none());
        counter.value = 3;
        assert_eq!(waiter(&mut counter), Some(Ok(Value::from(3))));
    }
}
