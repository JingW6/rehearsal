//! The `rehearsal` binary's parts: the three registries' lists ([`modules`]) and the
//! server shell's commands ([`shell`]: `up`, `down`, `status`, `set`).

#![forbid(unsafe_code)]

pub mod modules;
pub mod shell;
