//! One reader per source (design §06, §10). Every reader implements the kernel's
//! [`kernel::api::Source`] trait: it reads, and never writes.
//!
//! - [`files`]: importers for exports and files. The route with full history, no
//!   approval and no account risk.
//! - [`live`]: scheduled read-only connections and one-off documents.

#![forbid(unsafe_code)]

pub mod files;
pub mod live;
