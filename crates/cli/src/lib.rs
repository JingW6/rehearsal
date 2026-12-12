//! The `rehearsal` binary's parts: the three registries' lists ([`modules`]) and the
//! server shell's commands ([`shell`]: `up`, `down`, `status`, `set`), and the commands
//! of records in ([`records`]: `sync`, `add`, `ingest --stdin`, `scope`), and the
//! Ledger in the terminal ([`ledger`]), and choices played forward ([`simulate`]).

#![forbid(unsafe_code)]

pub mod ledger;
pub mod modules;
pub mod records;
pub mod retention;
pub mod shell;
pub mod simulate;
