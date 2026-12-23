//! Storage analysis engine for `ReclaimFS`.
//!
//! The command line tool and the desktop application are thin layers over this crate. It has no
//! user interface and no network access, and it never changes a file: it only reads.

#![warn(missing_docs)]

#[cfg(not(target_os = "linux"))]
compile_error!("ReclaimFS supports only Linux for now.");

pub mod detect;
pub mod duplicates;
pub mod explore;
mod lossy;
mod open;
pub mod plan;
pub mod portable;
pub mod scan;
pub mod settings;
pub mod snapshots;
pub mod store;
pub mod tree;
pub mod volumes;
