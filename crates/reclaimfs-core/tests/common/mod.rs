//! What the scanner tests share: fixture trees, the answer of GNU `du` and a reference walker.

#![allow(
    dead_code,
    unused_imports,
    reason = "every test binary compiles this module and uses only a part of it"
)]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod du;
mod fixtures;
mod walker;

pub(crate) use du::{Totals, du};
pub(crate) use fixtures::{Fixture, Tree};
pub(crate) use walker::{Measured, Reference, walk};
