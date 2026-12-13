//! Running a component: one engine with fuel on, no WASI, and a fresh instance for every
//! call under the fuel and memory limits.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use kernel::api::{Call, ModelPort};
use store::Db;
use wasmtime::component::{Component as Compiled, Linker};
use wasmtime::{Config, Engine, ResourceLimiter, Store, StoreContextMut};

use crate::allow::{Permit, permitted_with};
use crate::code::Component;
use crate::{Kind, Limits, MODEL, Refusal, Wording, hash_of};

/// A model port a component may be handed.
pub type Model = Arc<dyn ModelPort + Send + Sync>;

/// Memory growth past the limit is refused, and the refusal is remembered so the error
/// it causes reads as the memory limit, not a trap.
struct Fence {
    max: usize,
    hit: bool,
}

impl ResourceLimiter for Fence {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.max {
            self.hit = true;
            return Err(wasmtime::Error::msg("over the memory limit"));
        }
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= 100_000)
    }
}

struct State {
    fence: Fence,
    model: Option<Model>,
}

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = Config::new();
        config.consume_fuel(true);
        config.wasm_component_model(true);
        Engine::new(&config).expect("the WebAssembly engine starts")
    })
}

/// Compiled components, by content hash: compiling is the slow part.
fn compiled() -> &'static Mutex<BTreeMap<String, Compiled>> {
    static CACHE: OnceLock<Mutex<BTreeMap<String, Compiled>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Runs components under limits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Host {
    pub limits: Limits,
}

/// What one call hands the component.
pub(crate) enum Input<'a> {
    Text(&'a str),
    /// A source's cursor and the bytes read for it.
    Read(&'a str, &'a [u8]),
}

impl Host {
    pub fn new(limits: Limits) -> Host {
        Host { limits }
    }

    pub(crate) fn engine(&self) -> &'static Engine {
        engine()
    }

    /// Compile a component. A core module, or bytes that are not WebAssembly, are not one.
    pub(crate) fn compile(&self, bytes: &[u8]) -> Result<Compiled, Refusal> {
        let hash = hash_of(bytes);
        if let Some(c) = compiled().lock().expect("cache").get(&hash) {
            return Ok(c.clone());
        }
        let c = Compiled::new(engine(), bytes).map_err(|e| {
            Refusal::Shape(format!("it is not a WebAssembly component: {}", root(&e)))
        })?;
        compiled().lock().expect("cache").insert(hash, c.clone());
        Ok(c)
    }

    fn store(&self, model: Option<Model>) -> Result<Store<State>, Refusal> {
        let mut store = Store::new(
            engine(),
            State {
                fence: Fence {
                    max: self.limits.memory,
                    hit: false,
                },
                model,
            },
        );
        store.limiter(|s| &mut s.fence);
        store
            .set_fuel(self.limits.fuel)
            .map_err(|e| Refusal::Failed(e.to_string()))?;
        Ok(store)
    }

    /// Only what the kernel hands a component of this kind: for a form, the model port.
    fn linker(&self, kind: Kind) -> Result<Linker<State>, Refusal> {
        let mut linker = Linker::new(engine());
        if kind == Kind::Form {
            let mut model = linker
                .instance(MODEL)
                .map_err(|e| Refusal::Failed(e.to_string()))?;
            model
                .func_wrap(
                    "call",
                    |cx: StoreContextMut<'_, State>,
                     (call,): (String,)|
                     -> wasmtime::Result<(Result<String, String>,)> {
                        let port = cx.data().model.clone();
                        Ok((ask(port, &call),))
                    },
                )
                .map_err(|e| Refusal::Failed(e.to_string()))?;
        }
        Ok(linker)
    }

    /// Instantiate the component and call its kind's function once.
    pub(crate) fn call(
        &self,
        component: &Compiled,
        kind: Kind,
        input: Input<'_>,
        model: Option<Model>,
    ) -> Result<String, Refusal> {
        let mut store = self.store(model)?;
        let linker = self.linker(kind)?;
        let result = (|| {
            let instance = linker.instantiate(&mut store, component)?;
            let iface = instance
                .get_export_index(&mut store, None, kind.interface())
                .ok_or_else(|| shape(kind))?;
            let func = instance
                .get_export_index(&mut store, Some(&iface), kind.function())
                .ok_or_else(|| shape(kind))?;
            let out = match input {
                Input::Text(text) => {
                    let f = instance
                        .get_typed_func::<(&str,), (Result<String, String>,)>(&mut store, &func)
                        .map_err(|_| shape(kind))?;
                    let (out,) = f.call(&mut store, (text,))?;
                    f.post_return(&mut store)?;
                    out
                }
                Input::Read(cursor, data) => {
                    let f = instance
                        .get_typed_func::<(&str, &[u8]), (Result<String, String>,)>(
                            &mut store, &func,
                        )
                        .map_err(|_| shape(kind))?;
                    let (out,) = f.call(&mut store, (cursor, data))?;
                    f.post_return(&mut store)?;
                    out
                }
            };
            Ok::<_, wasmtime::Error>(out)
        })();
        match result {
            Ok(Ok(text)) => Ok(text),
            Ok(Err(said)) => Err(Refusal::Failed(format!("it returned an error: {said}"))),
            Err(e) => Err(self.stopped(&store, e)),
        }
    }

    /// Check a component and call it once with `input`: a form, an observer or a policy.
    /// Its kind's checks run first, as before any run.
    pub fn call_text(
        &self,
        bytes: &[u8],
        kind: Kind,
        input: &str,
        model: Option<Model>,
    ) -> Result<String, Refusal> {
        let compiled = crate::check::checked(self, bytes, kind)?;
        self.call(&compiled, kind, Input::Text(input), model)
    }

    /// Check a source component and call it once with a cursor and the bytes read for it.
    pub fn call_read(&self, bytes: &[u8], cursor: &str, data: &[u8]) -> Result<String, Refusal> {
        let compiled = crate::check::checked(self, bytes, Kind::Source)?;
        self.call(&compiled, Kind::Source, Input::Read(cursor, data), None)
    }

    /// Instantiate and look the kind's function up with its fixed types, without calling
    /// it.
    pub(crate) fn instantiate_only(&self, component: &Compiled, kind: Kind) -> Result<(), Refusal> {
        let mut store = self.store(None)?;
        let linker = self.linker(kind)?;
        let result = (|| {
            let instance = linker.instantiate(&mut store, component)?;
            let iface = instance
                .get_export_index(&mut store, None, kind.interface())
                .ok_or_else(|| shape(kind))?;
            let func = instance
                .get_export_index(&mut store, Some(&iface), kind.function())
                .ok_or_else(|| shape(kind))?;
            match kind {
                Kind::Source => instance
                    .get_typed_func::<(&str, &[u8]), (Result<String, String>,)>(&mut store, &func)
                    .map(drop),
                _ => instance
                    .get_typed_func::<(&str,), (Result<String, String>,)>(&mut store, &func)
                    .map(drop),
            }
            .map_err(|_| shape(kind))
        })();
        result.map_err(|e| self.stopped(&store, e))
    }

    /// What stopped a call, in words: the memory limit, fuel, its shape or a trap.
    fn stopped(&self, store: &Store<State>, e: wasmtime::Error) -> Refusal {
        if store.data().fence.hit {
            return Refusal::Memory;
        }
        if store.get_fuel().is_ok_and(|f| f == 0)
            || e.downcast_ref::<wasmtime::Trap>() == Some(&wasmtime::Trap::OutOfFuel)
        {
            return Refusal::Fuel;
        }
        if let Some(r) = e.downcast_ref::<Refusal>() {
            return r.clone();
        }
        Refusal::Failed(root(&e))
    }
}

fn shape(kind: Kind) -> wasmtime::Error {
    wasmtime::Error::new(Refusal::Shape(format!(
        "it does not export {} with its function `{}` as the interface fixes it",
        kind.interface(),
        kind.function()
    )))
}

fn root(e: &wasmtime::Error) -> String {
    e.chain()
        .last()
        .map(ToString::to_string)
        .unwrap_or_else(|| e.to_string())
}

/// One model call from a form, through the port the kernel handed it.
fn ask(port: Option<Model>, call: &str) -> Result<String, String> {
    let port = port.ok_or("no model port was handed to this component")?;
    let call: Call = serde_json::from_str(call).map_err(|e| format!("not a model call: {e}"))?;
    let reply = port.call(&call).map_err(|e| e.0)?;
    serde_json::to_string(&reply).map_err(|e| e.to_string())
}

/// A code pack's components, loaded at the hash you allowed.
pub struct Running {
    pub pack: String,
    /// The content hash it was allowed at.
    pub hash: String,
    host: Host,
    wording: Wording,
    components: Vec<(Component, Kind, Compiled)>,
    errors: Mutex<Vec<String>>,
}

impl std::fmt::Debug for Running {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Running")
            .field("pack", &self.pack)
            .field("hash", &self.hash)
            .finish()
    }
}

/// Load a code pack's components to run, if you allowed its code at the hash it is pinned
/// to and its files are the bytes you allowed. Each is checked again before it is kept.
pub fn start(db: &Db, pack: &str, host: Host) -> Result<Running, Refusal> {
    start_with(db, pack, host, Wording::FIXED)
}

pub(crate) fn start_with(
    db: &Db,
    pack: &str,
    host: Host,
    wording: Wording,
) -> Result<Running, Refusal> {
    let Permit {
        pack: name,
        hash,
        components,
        dir,
    } = permitted_with(db, pack, wording)?;
    let mut loaded = Vec::new();
    for c in components {
        let kind = c.kind.ok_or_else(|| {
            Refusal::Off(format!("component {} does not say its kind", c.component))
        })?;
        let bytes = crate::code::read(&dir, &name, &c)?;
        if !wording.allow_follows_pack && hash_of(&bytes) != c.hash {
            return Err(Refusal::Off(format!(
                "component {} changed on disk since you allowed it: allow the pack again",
                c.component
            )));
        }
        let compiled = crate::check::checked(&host, &bytes, kind)?;
        loaded.push((c, kind, compiled));
    }
    Ok(Running {
        pack: name,
        hash,
        host,
        wording,
        components: loaded,
        errors: Mutex::new(Vec::new()),
    })
}

impl Running {
    /// Whether it may still run: you allowed the pack at the hash it is pinned to now.
    pub fn alive(&self, db: &Db) -> bool {
        match permitted_with(db, &self.pack, self.wording) {
            Ok(p) => self.wording.allow_follows_pack || p.hash == self.hash,
            Err(_) => false,
        }
    }

    /// The components it runs, with their kinds.
    pub fn components(&self) -> impl Iterator<Item = (&Component, Kind)> {
        self.components.iter().map(|(c, k, _)| (c, *k))
    }

    /// What its components failed at, latest last.
    pub fn errors(&self) -> Vec<String> {
        self.errors.lock().expect("errors").clone()
    }

    pub(crate) fn note(&self, error: String) {
        self.errors.lock().expect("errors").push(error);
    }

    /// Call one component by name.
    pub(crate) fn call(
        &self,
        name: &str,
        kind: Kind,
        input: Input<'_>,
        model: Option<Model>,
    ) -> Result<String, Refusal> {
        let (_, _, compiled) = self
            .components
            .iter()
            .find(|(c, k, _)| *k == kind && c.is(&self.pack, name))
            .ok_or_else(|| Refusal::Missing(format!("pack {} runs no {kind} {name}", self.pack)))?;
        self.host.call(compiled, kind, input, model)
    }
}

/// For the property tests: start a pack under the rules as first worded.
#[cfg(feature = "first-wording")]
pub fn start_as_first_worded(
    db: &Db,
    pack: &str,
    host: Host,
    flaws: &[crate::FirstWording],
) -> Result<Running, Refusal> {
    start_with(db, pack, host, Wording::first_worded(flaws))
}
