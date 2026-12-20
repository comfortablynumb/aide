use crate::manifest::{Capability, Manifest};
use crate::PluginError;
use wasmi::{Caller, Config, Engine, Error, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder};

/// Instructions a single command may execute, roughly.
const FUEL: u64 = 2_000_000_000;
const MAX_MEMORY: usize = 64 << 20;
const MAX_TEXT: usize = 16 << 20;

/// Editor text handed to a plugin; only what its capabilities allow is read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    pub selection: String,
    pub buffer: String,
    pub path: String,
}

/// Something a plugin asked the IDE to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    ReplaceSelection(String),
    Status(String),
    Log(String),
}

struct Session {
    manifest: Manifest,
    input: Input,
    effects: Vec<Effect>,
    limits: StoreLimits,
}

impl Session {
    fn require(&self, capability: Capability) -> Result<(), Error> {
        match self.manifest.allows(capability) {
            true => Ok(()),
            false => Err(Error::new(PluginError::Denied(capability.name()).to_string())),
        }
    }

    /// The text a `kind` argument refers to, after the capability check.
    fn text(&self, kind: i32) -> Result<&str, Error> {
        match kind {
            0 => self.require(Capability::SelectionRead).map(|()| self.input.selection.as_str()),
            1 => self.require(Capability::BufferRead).map(|()| self.input.buffer.as_str()),
            2 => Ok(self.input.path.as_str()),
            _ => Err(Error::new(format!("unknown text kind {kind}"))),
        }
    }
}

/// A compiled plugin module with its manifest.
pub struct Plugin {
    pub manifest: Manifest,
    engine: Engine,
    module: Module,
}

fn memory_of(caller: &Caller<'_, Session>) -> Result<Memory, Error> {
    caller.get_export("memory").and_then(Extern::into_memory).ok_or_else(|| Error::new("the plugin does not export `memory`"))
}

/// Reads a UTF-8 string the plugin passed as pointer and length.
fn guest_text(caller: &Caller<'_, Session>, ptr: i32, len: i32) -> Result<String, Error> {
    let len = usize::try_from(len).ok().filter(|len| *len <= MAX_TEXT).ok_or_else(|| Error::new("text too long"))?;
    let mut bytes = vec![0; len];
    memory_of(caller)?.read(caller, ptr as u32 as usize, &mut bytes).map_err(|_| Error::new("text outside the plugin's memory"))?;
    String::from_utf8(bytes).map_err(|_| Error::new("text is not valid UTF-8"))
}

fn link(engine: &Engine) -> Result<Linker<Session>, Error> {
    let mut linker = Linker::new(engine);
    linker.func_wrap("aide", "text_len", |caller: Caller<'_, Session>, kind: i32| -> Result<i32, Error> { Ok(caller.data().text(kind)?.len() as i32) })?;
    linker.func_wrap("aide", "text_read", |mut caller: Caller<'_, Session>, kind: i32, ptr: i32| -> Result<(), Error> {
        let text = caller.data().text(kind)?.to_string();
        memory_of(&caller)?.write(&mut caller, ptr as u32 as usize, text.as_bytes()).map_err(|_| Error::new("destination outside the plugin's memory"))
    })?;
    linker.func_wrap("aide", "replace_selection", |mut caller: Caller<'_, Session>, ptr: i32, len: i32| -> Result<(), Error> {
        caller.data().require(Capability::SelectionWrite)?;
        let text = guest_text(&caller, ptr, len)?;
        caller.data_mut().effects.push(Effect::ReplaceSelection(text));
        Ok(())
    })?;
    linker.func_wrap("aide", "set_status", |mut caller: Caller<'_, Session>, ptr: i32, len: i32| -> Result<(), Error> {
        caller.data().require(Capability::Status)?;
        let text = guest_text(&caller, ptr, len)?;
        caller.data_mut().effects.push(Effect::Status(text));
        Ok(())
    })?;
    linker.func_wrap("aide", "log", |mut caller: Caller<'_, Session>, ptr: i32, len: i32| -> Result<(), Error> {
        let text = guest_text(&caller, ptr, len)?;
        caller.data_mut().effects.push(Effect::Log(text));
        Ok(())
    })?;
    Ok(linker)
}

/// The plugin's own message when it broke a rule, else the engine's.
fn run_error(error: Error) -> PluginError {
    PluginError::Run(error.to_string())
}

impl Plugin {
    /// Compiles `wasm` (a binary module, or its text format) for `manifest`.
    pub fn new(manifest: Manifest, wasm: &[u8]) -> Result<Self, PluginError> {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let binary = wat::parse_bytes(wasm).map_err(|error| PluginError::Module(error.to_string()))?;
        let module = Module::new(&engine, &binary).map_err(|error| PluginError::Module(error.to_string()))?;
        Ok(Self { manifest, engine, module })
    }

    /// Runs the command at `index` in a fresh instance and returns what it
    /// asked for. Nothing is applied when the plugin fails.
    pub fn run(&self, index: usize, input: Input) -> Result<Vec<Effect>, PluginError> {
        let limits = StoreLimitsBuilder::new().memory_size(MAX_MEMORY).build();
        let session = Session { manifest: self.manifest.clone(), input, effects: Vec::new(), limits };
        let mut store = Store::new(&self.engine, session);
        store.limiter(|session| &mut session.limits);
        store.set_fuel(FUEL).map_err(run_error)?;
        let linker = link(&self.engine).map_err(run_error)?;
        let instance = linker.instantiate_and_start(&mut store, &self.module).map_err(|error| PluginError::Module(error.to_string()))?;
        let run = instance
            .get_typed_func::<i32, i32>(&store, "aide_run")
            .map_err(|_| PluginError::Module("the plugin does not export `aide_run(i32) -> i32`".into()))?;
        let status = run.call(&mut store, index as i32).map_err(run_error)?;

        match status {
            0 => Ok(store.into_data().effects),
            code => Err(PluginError::Run(format!("the command returned status {code}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Command 0 upper-cases ASCII in the selection, 1 loops forever,
    /// 2 reads the whole buffer, 3 reports the selection length as status.
    const WAT: &str = r#"
(module
  (import "aide" "text_len" (func $text_len (param i32) (result i32)))
  (import "aide" "text_read" (func $text_read (param i32 i32)))
  (import "aide" "replace_selection" (func $replace (param i32 i32)))
  (import "aide" "set_status" (func $status (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "ok")
  (func $upper (local $len i32) (local $i i32) (local $c i32)
    (local.set $len (call $text_len (i32.const 0)))
    (call $text_read (i32.const 0) (i32.const 16))
    (block $done (loop $next
      (br_if $done (i32.ge_u (local.get $i) (local.get $len)))
      (local.set $c (i32.load8_u (i32.add (i32.const 16) (local.get $i))))
      (if (i32.and (i32.ge_u (local.get $c) (i32.const 97)) (i32.le_u (local.get $c) (i32.const 122)))
        (then (i32.store8 (i32.add (i32.const 16) (local.get $i)) (i32.sub (local.get $c) (i32.const 32)))))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br $next)))
    (call $replace (i32.const 16) (local.get $len)))
  (func (export "aide_run") (param $command i32) (result i32)
    (if (i32.eq (local.get $command) (i32.const 0)) (then (call $upper)))
    (if (i32.eq (local.get $command) (i32.const 1)) (then (loop $forever (br $forever))))
    (if (i32.eq (local.get $command) (i32.const 2)) (then (drop (call $text_len (i32.const 1)))))
    (if (i32.eq (local.get $command) (i32.const 3)) (then (call $status (i32.const 0) (i32.const 2))))
    (if (i32.eq (local.get $command) (i32.const 4)) (then (return (i32.const 7))))
    (i32.const 0)))
"#;

    fn plugin(capabilities: &str) -> Plugin {
        let manifest = Manifest::parse(&format!("name = \"demo\"\nwasm = \"demo.wasm\"\ncapabilities = [{capabilities}]")).unwrap();
        Plugin::new(manifest, &wat::parse_str(WAT).unwrap()).unwrap()
    }

    fn input() -> Input {
        Input { selection: "héllo wasm".into(), buffer: "all of it".into(), path: "/w/a.txt".into() }
    }

    #[test]
    fn a_command_reads_and_replaces_the_selection() {
        let effects = plugin(r#""selection.read", "selection.write""#).run(0, input()).unwrap();
        assert_eq!(effects, [Effect::ReplaceSelection("HéLLO WASM".into())]);
    }

    #[test]
    fn missing_capabilities_are_refused() {
        let reader = plugin(r#""selection.read""#);
        assert!(reader.run(0, input()).unwrap_err().to_string().contains("selection.write"));
        assert!(reader.run(2, input()).unwrap_err().to_string().contains("buffer.read"));
        assert!(reader.run(3, input()).unwrap_err().to_string().contains("status"));
        assert_eq!(plugin(r#""status""#).run(3, input()).unwrap(), [Effect::Status("ok".into())]);
    }

    #[test]
    fn runaway_and_failing_commands_are_stopped() {
        let plugin = plugin("");
        assert!(matches!(plugin.run(1, input()), Err(PluginError::Run(_))));
        assert_eq!(plugin.run(4, input()), Err(PluginError::Run("the command returned status 7".into())));
    }

    #[test]
    fn rejects_modules_that_are_not_plugins() {
        let manifest = Manifest::parse("name = \"demo\"\nwasm = \"demo.wasm\"").unwrap();
        assert!(matches!(Plugin::new(manifest.clone(), b"not wasm"), Err(PluginError::Module(_))));
        let empty = Plugin::new(manifest, &wat::parse_str("(module)").unwrap()).unwrap();
        assert!(matches!(empty.run(0, Input::default()), Err(PluginError::Module(_))));
    }
}
