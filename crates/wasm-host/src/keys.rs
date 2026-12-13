//! A component's place in a set-up key (sentence 6; design §03 "A new combination is a
//! new model"): its version is its content hash. So forecasts from a component start
//! unscored, and a new component, however small the change, starts a new track record.

use kernel::ledger::ObserverKey;
use kernel::nouns::EventType;

use crate::Wording;
use crate::code::components_of;

/// The version a component carries in a set-up key.
fn version(hash: &str) -> String {
    format!("sha256:{hash}")
}

/// The observer key of a code observer named `observer` in a pack whose manifest lists
/// `code`. It reads what the component declares, or every type in `all` when it declares
/// nothing. A component the list does not hold has no hash to be scored under, and is
/// keyed as unlisted.
pub fn observer_key(
    code: Option<&str>,
    pack: &str,
    observer: &str,
    all: impl IntoIterator<Item = EventType>,
) -> ObserverKey {
    observer_key_with(code, pack, observer, all, Wording::FIXED)
}

pub fn observer_key_with(
    code: Option<&str>,
    pack: &str,
    observer: &str,
    all: impl IntoIterator<Item = EventType>,
    wording: Wording,
) -> ObserverKey {
    let listed = components_of(code)
        .unwrap_or_default()
        .into_iter()
        .find(|c| c.is(pack, observer));
    let version = match &listed {
        // As first worded, the record followed the pack, whatever its code.
        _ if wording.badge_follows_pack => String::new(),
        Some(c) => version(&c.hash),
        None => "unlisted".to_owned(),
    };
    let reads = match listed {
        Some(c) if !c.reads.is_empty() => c.reads.into_iter().map(EventType::new).collect(),
        _ => all.into_iter().collect(),
    };
    ObserverKey {
        observer: observer.to_owned(),
        version,
        reads,
    }
}

/// The `form_version` a behaviour run by the code form `form` must declare: the
/// component's content hash. None if the pack lists no such component.
pub fn form_version(code: Option<&str>, pack: &str, form: &str) -> Option<String> {
    components_of(code)
        .ok()?
        .into_iter()
        .find(|c| c.is(pack, form))
        .map(|c| version(&c.hash))
}
