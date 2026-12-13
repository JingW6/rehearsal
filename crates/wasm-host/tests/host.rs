//! The WebAssembly host on real components (sentence 5; Done when 1, first half): a
//! component runs with no files, no network and no clock except what the kernel hands
//! it, under fuel and memory limits, and each kind sits behind the kernel trait it
//! extends.

mod support;

use std::sync::{Arc, Mutex};

use kernel::api::{Call, ModelError, ModelPort, Reply};
use support::{Body, component, core_module, form_asking, shaped};
use wasm_host::{Host, Kind, Limits, Refusal, inspect};

#[test]
fn a_component_that_asks_for_a_file_is_refused() {
    for kind in Kind::ALL {
        let bytes = component(
            kind,
            &["wasi:filesystem/preopens@0.2.0"],
            Body::Reply("{}".into()),
        );
        let refused = inspect(&bytes, kind).unwrap_err();
        assert_eq!(
            refused,
            Refusal::Asks {
                import: "wasi:filesystem/preopens@0.2.0".into(),
                what: "a file"
            },
            "{kind}"
        );
        // And it does not run, whatever is asked of it.
        assert_eq!(
            Host::default()
                .call_text(&bytes, kind, "{}", None)
                .unwrap_err(),
            refused
        );
    }
}

#[test]
fn a_component_that_asks_for_the_network_is_refused() {
    for import in [
        "wasi:sockets/tcp@0.2.0",
        "wasi:sockets/ip-name-lookup@0.2.0",
        "wasi:http/outgoing-handler@0.2.0",
    ] {
        let bytes = component(Kind::Observer, &[import], Body::Reply("{}".into()));
        match inspect(&bytes, Kind::Observer) {
            Err(Refusal::Asks { what, .. }) => assert_eq!(what, "the network", "{import}"),
            other => panic!("{import}: {other:?}"),
        }
    }
}

#[test]
fn a_component_that_asks_for_a_clock_or_anything_else_is_refused() {
    for (import, what) in [
        ("wasi:clocks/wall-clock@0.2.0", "a clock"),
        ("wasi:clocks/monotonic-clock@0.2.0", "a clock"),
        ("wasi:random/random@0.2.0", "randomness of its own"),
        (
            "wasi:cli/environment@0.2.0",
            "something the kernel does not hand a component",
        ),
    ] {
        let bytes = component(Kind::Form, &[import], Body::Reply("[]".into()));
        match inspect(&bytes, Kind::Form) {
            Err(Refusal::Asks { what: said, .. }) => assert_eq!(said, what, "{import}"),
            other => panic!("{import}: {other:?}"),
        }
    }
}

#[test]
fn only_a_form_is_handed_the_model_port() {
    let call = r#"{"model":"m","prompt_set":"p","prompt":"hi","seed":1,"schema":null}"#;
    let form = form_asking(call);
    let seen = inspect(&form, Kind::Form).unwrap();
    assert_eq!(seen.imports, vec![wasm_host::MODEL.to_owned()]);
    // The same import on an observer is refused.
    let observer = component(
        Kind::Observer,
        &[wasm_host::MODEL],
        Body::Reply("{}".into()),
    );
    assert!(matches!(
        inspect(&observer, Kind::Observer),
        Err(Refusal::Asks { .. })
    ));
}

/// Keeps every call and answers each with one text.
#[derive(Default)]
struct Port {
    calls: Mutex<Vec<Call>>,
}

impl ModelPort for Port {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        self.calls.lock().unwrap().push(call.clone());
        Ok(Reply {
            text: "said".into(),
            finish_reason: "end_turn".into(),
        })
    }
}

#[test]
fn a_form_reaches_out_only_through_the_model_port_it_is_handed() {
    let call = r#"{"model":"m","prompt_set":"p","prompt":"hi","seed":1,"schema":null}"#;
    let form = form_asking(call);
    let port = Arc::new(Port::default());
    let out = Host::default()
        .call_text(&form, Kind::Form, "{}", Some(port.clone()))
        .unwrap();
    let reply: Reply = serde_json::from_str(&out).unwrap();
    assert_eq!(reply.text, "said");
    assert_eq!(port.calls.lock().unwrap().len(), 1);
    assert_eq!(port.calls.lock().unwrap()[0].prompt, "hi");
    // Handed no port, its call comes back refused and nothing is reached.
    let out = Host::default()
        .call_text(&form, Kind::Form, "{}", None)
        .unwrap();
    assert_eq!(out, "no model port was handed to this component");
}

#[test]
fn what_a_component_is_handed_comes_back_to_it_intact() {
    let echo = component(Kind::Observer, &[], Body::Echo);
    let text = r#"{"events":[],"read_to":"…","note":"ünïcode ✓"}"#;
    assert_eq!(
        Host::default()
            .call_text(&echo, Kind::Observer, text, None)
            .unwrap(),
        text
    );
    let source = component(Kind::Source, &[], Body::Echo);
    let data = b"{\"rows\": 3}".repeat(10_000);
    assert_eq!(
        Host::default()
            .call_read(&source, "{}", &data)
            .unwrap()
            .as_bytes(),
        data.as_slice()
    );
}

#[test]
fn fuel_stops_a_component_that_never_ends() {
    let spin = component(Kind::Policy, &[], Body::Spin);
    let host = Host::new(Limits {
        fuel: 5_000_000,
        ..Limits::default()
    });
    assert_eq!(
        host.call_text(&spin, Kind::Policy, "{}", None).unwrap_err(),
        Refusal::Fuel
    );
}

#[test]
fn the_memory_limit_stops_a_component_that_grows_past_it() {
    let host = Host::new(Limits {
        memory: 4 << 20,
        ..Limits::default()
    });
    // 64 pages of 64 KiB is 4 MiB more than the one it starts with.
    let grow = component(Kind::Observer, &[], Body::Grow(64));
    assert_eq!(
        host.call_text(&grow, Kind::Observer, "{}", None)
            .unwrap_err(),
        Refusal::Memory
    );
    // Within the limit it runs.
    let fits = component(Kind::Observer, &[], Body::Grow(8));
    assert!(host.call_text(&fits, Kind::Observer, "{}", None).is_ok());
    // An input bigger than the limit cannot be handed over either.
    let echo = component(Kind::Observer, &[], Body::Echo);
    let big = "x".repeat(5 << 20);
    assert_eq!(
        host.call_text(&echo, Kind::Observer, &big, None)
            .unwrap_err(),
        Refusal::Memory
    );
}

#[test]
fn a_component_must_be_a_component_of_its_kind() {
    assert!(matches!(
        inspect(&core_module(), Kind::Observer),
        Err(Refusal::Shape(_))
    ));
    assert!(matches!(
        inspect(b"not webassembly", Kind::Observer),
        Err(Refusal::Shape(_))
    ));
    // An observer is not a form.
    let observer = component(Kind::Observer, &[], Body::Reply("{}".into()));
    assert!(matches!(
        inspect(&observer, Kind::Form),
        Err(Refusal::Shape(_))
    ));
    // The right interface with another kind's signature is refused.
    let wrong = shaped(Kind::Observer, Kind::Source, &[], Body::Echo);
    assert!(matches!(
        inspect(&wrong, Kind::Source),
        Err(Refusal::Shape(_))
    ));
    let wrong = shaped(Kind::Source, Kind::Policy, &[], Body::Echo);
    assert!(matches!(
        inspect(&wrong, Kind::Policy),
        Err(Refusal::Shape(_))
    ));
}

#[test]
fn an_error_the_component_returns_is_a_failure_not_an_answer() {
    let failing = component(Kind::Observer, &[], Body::Error("cannot read".into()));
    assert_eq!(
        Host::default()
            .call_text(&failing, Kind::Observer, "{}", None)
            .unwrap_err(),
        Refusal::Failed("it returned an error: cannot read".into())
    );
}

#[test]
fn the_same_input_gives_the_same_output_and_nothing_is_carried_between_calls() {
    // The bump allocator would hand out new memory on a second call into the same
    // instance; each call starts from a fresh one, so the echo is the same every time.
    let echo = component(Kind::Observer, &[], Body::Echo);
    let host = Host::default();
    let first = host.call_text(&echo, Kind::Observer, "same", None).unwrap();
    for _ in 0..3 {
        assert_eq!(
            host.call_text(&echo, Kind::Observer, "same", None).unwrap(),
            first
        );
    }
}
