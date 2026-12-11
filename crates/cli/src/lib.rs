//! The `rehearsal` binary's parts: the three registries' lists ([`modules`]) and the
//! server shell's commands ([`shell`]: `up`, `down`, `status`, `set`), and the commands
//! of records in ([`records`]: `sync`, `add`, `ingest --stdin`, `scope`).

#![forbid(unsafe_code)]

pub mod modules;
pub mod records;
pub mod shell;
