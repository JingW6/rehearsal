//! Asking twice (package 6.3, builds 2 and 8). Erasure and wipe show what will go, and
//! run only when the second ask names exactly that: a token drawn from the subject and
//! the plan that was shown. If anything changed in between, such as a sync that brought
//! in more of the person's records, the token no longer matches and nothing is erased.
//!
//! The two asks themselves are the caller's: the CLI asks for `yes`, then for the name;
//! the screen shows what will go, then asks again.

use serde::Serialize;

/// The token for erasing `subject` as `plan` describes it.
pub fn token(subject: &str, plan: &impl Serialize) -> String {
    let shown = serde_json::to_string(plan).expect("a plan serializes");
    store::sha256_hex(format!("{subject}\n{shown}").as_bytes())
}

/// Whether `given` is the token for this subject and plan.
pub fn matches(given: &str, subject: &str, plan: &impl Serialize) -> bool {
    let want = token(subject, plan);
    given.len() == want.len()
        && given
            .bytes()
            .zip(want.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}
