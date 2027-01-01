//! What a server is told about the client when it starts, and the
//! settings it may ask for.

use serde_json::{json, Value};

/// How a server is started, besides its folder.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClientSetup {
    /// `initializationOptions`: what only this server knows.
    pub options: Value,
    /// The settings of the server, by section.
    pub settings: Value,
    /// Whether completions may have places to fill in, and the server may
    /// ask for its settings. Some servers complete nothing without.
    pub full: bool,
}

impl ClientSetup {
    /// Adds what this setup allows to the parameters of `initialize`.
    pub(crate) fn describe(&self, params: &mut Value) {
        if !self.options.is_null() {
            params["initializationOptions"] = self.options.clone();
        }

        if self.full {
            params["capabilities"]["textDocument"]["completion"]["completionItem"]["snippetSupport"] = json!(true);
        }

        if self.full || !self.settings.is_null() {
            params["capabilities"]["workspace"]["configuration"] = json!(true);
            params["capabilities"]["workspace"]["didChangeConfiguration"] = json!({});
        }
    }

    /// The settings below `section`, such as `python.analysis`; all of
    /// them without one.
    fn section(&self, section: Option<&str>) -> Value {
        let mut names = section.unwrap_or_default().split('.').filter(|name| !name.is_empty());
        names.try_fold(&self.settings, |found, name| found.get(name)).cloned().unwrap_or_default()
    }

    /// The answer to `workspace/configuration`: one value per item.
    pub(crate) fn answer(&self, params: Option<&Value>) -> Value {
        let items = params.and_then(|params| params.get("items")).and_then(Value::as_array);
        items.into_iter().flatten().map(|item| self.section(item.get("section").and_then(Value::as_str))).collect()
    }

    /// What tells the server its settings once it runs, for those that
    /// do not ask.
    pub(crate) fn announcement(&self) -> Option<Value> {
        (!self.settings.is_null()).then(|| json!({ "settings": self.settings }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_answered_by_section() {
        let settings = json!({ "python": { "analysis": { "typeCheckingMode": "strict" } }, "yaml": null });
        let setup = ClientSetup { settings: settings.clone(), ..Default::default() };
        let ask = json!({ "items": [{ "section": "python.analysis" }, { "section": "pyright" }, { "scopeUri": "file:///w" }] });
        assert_eq!(setup.answer(Some(&ask)), json!([{ "typeCheckingMode": "strict" }, null, settings]));
        assert_eq!(ClientSetup::default().answer(Some(&ask)), json!([null, null, null]));
        assert_eq!((ClientSetup::default().answer(None), ClientSetup::default().announcement()), (json!([]), None));
        assert_eq!(setup.announcement().unwrap()["settings"], settings);
    }

    #[test]
    fn a_plain_setup_leaves_the_handshake_alone() {
        let plain = crate::params::initialize(Some("/w"), 1);
        let described = |setup: ClientSetup| {
            let mut params = plain.clone();
            setup.describe(&mut params);
            params
        };
        assert_eq!(described(ClientSetup::default()), plain);
        let full = described(ClientSetup { full: true, ..Default::default() });
        assert_eq!(full["capabilities"]["textDocument"]["completion"]["completionItem"]["snippetSupport"], true);
        assert_eq!((&full["capabilities"]["workspace"]["configuration"], full.get("initializationOptions")), (&json!(true), None));
        let optioned = described(ClientSetup { options: json!({ "a": 1 }), ..Default::default() });
        assert_eq!((&optioned["initializationOptions"]["a"], optioned["capabilities"]["workspace"].get("configuration")), (&json!(1), None));
    }
}
