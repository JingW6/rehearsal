//! The `rehearsal` binary's parts: the three registries' lists ([`modules`]) and the
//! server shell's commands ([`shell`]: `up`, `down`, `status`, `set`), and the commands
//! of records in ([`records`]: `sync`, `add`, `ingest --stdin`, `scope`), and the
//! Ledger in the terminal ([`ledger`]), choices played forward ([`simulate`]), and
//! action items in the terminal ([`items`]).

#![forbid(unsafe_code)]

pub mod items;
pub mod intake;
pub mod ledger;
pub mod modules;
pub mod recommend;
pub mod records;
pub mod rehearse;
pub mod retention;
pub mod shell;
pub mod simulate;
