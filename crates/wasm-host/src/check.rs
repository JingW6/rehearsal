//! The check before a component is allowed or run: what it imports, what it exports, and
//! that its one function has the fixed signature.

use serde::Serialize;
use wasmtime::component::Component as Compiled;
use wasmtime::component::types::ComponentItem;

use crate::run::Host;
use crate::{Kind, MODEL, Refusal, hash_of};

/// What a component is, as read from its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Inspection {
    pub kind: Kind,
    /// The SHA-256 of its bytes.
    pub hash: String,
    pub bytes: usize,
    /// What it imports: nothing, or a form's model port.
    pub imports: Vec<String>,
    pub exports: Vec<String>,
}

/// What an import asks for, in words.
fn what(import: &str) -> &'static str {
    let name = import.to_ascii_lowercase();
    let is = |prefix: &str| name.starts_with(prefix);
    if is("wasi:filesystem") {
        "a file"
    } else if is("wasi:sockets") || is("wasi:http") {
        "the network"
    } else if is("wasi:clocks") {
        "a clock"
    } else if is("wasi:random") {
        "randomness of its own"
    } else if name == MODEL {
        "the model port, which only a form is handed"
    } else {
        "something the kernel does not hand a component"
    }
}

/// Read a component's imports and exports, and refuse it if it asks for anything the
/// kernel does not hand its kind or lacks its kind's function. It is then instantiated
/// once, under the limits and with nothing else linked, to check the function's
/// signature; it is not called.
pub fn inspect(bytes: &[u8], kind: Kind) -> Result<Inspection, Refusal> {
    let host = Host::default();
    let compiled = host.compile(bytes)?;
    let (imports, exports) = items(&host, &compiled);
    check(kind, &imports, &exports, &host, &compiled)?;
    Ok(Inspection {
        kind,
        hash: hash_of(bytes),
        bytes: bytes.len(),
        imports,
        exports,
    })
}

/// Compile and check, for a component about to run.
pub(crate) fn checked(host: &Host, bytes: &[u8], kind: Kind) -> Result<Compiled, Refusal> {
    let compiled = host.compile(bytes)?;
    let (imports, exports) = items(host, &compiled);
    check(kind, &imports, &exports, host, &compiled)?;
    Ok(compiled)
}

fn items(host: &Host, compiled: &Compiled) -> (Vec<String>, Vec<String>) {
    let engine = host.engine();
    let ty = compiled.component_type();
    let imports = ty.imports(engine).map(|(n, _)| n.to_owned()).collect();
    let exports = ty.exports(engine).map(|(n, _)| n.to_owned()).collect();
    (imports, exports)
}

fn check(
    kind: Kind,
    imports: &[String],
    exports: &[String],
    host: &Host,
    compiled: &Compiled,
) -> Result<(), Refusal> {
    if let Some(import) = imports.iter().find(|i| !kind.may_import(i)) {
        return Err(Refusal::Asks {
            import: import.clone(),
            what: what(import),
        });
    }
    let engine = host.engine();
    let ty = compiled.component_type();
    let has = ty
        .exports(engine)
        .find(|(n, _)| *n == kind.interface())
        .is_some_and(|(_, item)| match item {
            ComponentItem::ComponentInstance(i) => i
                .exports(engine)
                .any(|(n, f)| n == kind.function() && matches!(f, ComponentItem::ComponentFunc(_))),
            _ => false,
        });
    if !has {
        return Err(Refusal::Shape(format!(
            "it does not export {} with its function `{}` (it exports: {})",
            kind.interface(),
            kind.function(),
            if exports.is_empty() {
                "nothing".to_owned()
            } else {
                exports.join(", ")
            }
        )));
    }
    // The signature, by looking the function up with its fixed types. Only a form's model
    // port is linked, so nothing else could be reached even if the import check missed it.
    host.signature(compiled, kind)
}

impl Host {
    /// Instantiate under the limits and look the function up with its fixed types. The
    /// function is not called.
    pub(crate) fn signature(&self, compiled: &Compiled, kind: Kind) -> Result<(), Refusal> {
        match self.probe(compiled, kind) {
            Ok(()) => Ok(()),
            Err(Refusal::Failed(why)) => Err(Refusal::Shape(format!(
                "it does not start or does not have the fixed signature: {why}"
            ))),
            Err(other) => Err(other),
        }
    }

    fn probe(&self, compiled: &Compiled, kind: Kind) -> Result<(), Refusal> {
        self.instantiate_only(compiled, kind)
    }
}
