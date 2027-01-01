//! A scripted debug session for tests: the adapter's side is played by
//! the test, message by message.

use crate::ide::Ide;
use crate::services::{test_services_with, Services};
use aide_process::{MockProcessHost, MockRun};
use aide_runner::{Action, RunConfig, Toolchain};
use aide_workspace::MemoryFs;
use serde_json::{json, Value};

pub(crate) const SOURCE: &str = "/w/main.c";

pub(crate) fn ide() -> Ide {
    started(services(MockProcessHost::new().installed("lldb-dap").on("lldb-dap", MockRun::ok(""))))
}

pub(crate) fn services(host: MockProcessHost) -> Services {
    test_services_with(MemoryFs::new().with_file(SOURCE, "int main() {\n    int total = 4;\n    return total;\n}\n"), host)
}

/// Debugs a C program with one breakpoint; its adapter has not answered.
pub(crate) fn started(services: Services) -> Ide {
    let mut ide = Ide::new(services);
    let mut config = RunConfig::new("app", Action::Run, Toolchain::File).step(aide_process::CommandSpec::new("/w/app").args(["one"]).cwd("/w"));
    config.program = Some("/w/app".into());
    ide.set_breakpoint(SOURCE, 2, Some(aide_dap::SourceBreakpoint::at(2)));
    ide.debug_config(config).unwrap();
    ide
}

pub(crate) fn respond(ide: &mut Ide, seq: u64, body: Value) {
    ide.debug_message(&json!({ "type": "response", "request_seq": seq, "success": true, "body": body }));
}

pub(crate) fn event(ide: &mut Ide, name: &str, body: Value) {
    ide.debug_message(&json!({ "type": "event", "event": name, "body": body }));
}

/// Runs the handshake and a breakpoint stop with one frame and one local.
pub(crate) fn paused() -> Ide {
    paused_with(json!({}))
}

/// The same with an adapter that has these capabilities.
pub(crate) fn paused_with(capabilities: Value) -> Ide {
    let mut ide = ide();
    respond(&mut ide, 1, capabilities);
    event(&mut ide, "initialized", Value::Null);
    respond(&mut ide, 3, json!({ "breakpoints": [{ "verified": false, "line": 2, "message": "pending" }] }));
    respond(&mut ide, 2, json!({}));
    assert_eq!((ide.debug.phase(), ide.debug.is_verified(SOURCE, 2)), ("running", false));
    event(&mut ide, "stopped", json!({ "reason": "breakpoint", "threadId": 7 }));
    assert!(!ide.debug.is_settled());
    respond(&mut ide, 5, json!({ "threads": [{ "id": 7, "name": "main" }] }));
    respond(&mut ide, 6, json!({ "stackFrames": [{ "id": 70, "name": "main", "source": { "path": SOURCE }, "line": 2, "column": 5 }] }));
    respond(
        &mut ide,
        7,
        json!({ "scopes": [{ "name": "Locals", "variablesReference": 100 }, { "name": "Registers", "variablesReference": 101, "expensive": true }] }),
    );
    respond(&mut ide, 8, json!({ "variables": [{ "name": "point", "value": "{...}", "type": "struct point", "variablesReference": 200 }] }));
    ide
}
