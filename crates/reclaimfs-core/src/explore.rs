//! Questions about a finished scan: what a directory holds, what a map of it shows, and which files
//! are large.
//!
//! The tree of a scan can have millions of entries and stays where it is. Every answer is small enough
//! to be sent to a user interface, and refers to entries by [`NodeId`](crate::tree::NodeId).

mod large;
mod listing;
#[cfg(test)]
pub(crate) mod testing;
mod treemap;

pub(crate) use large::by_path;
pub use large::{LargeFile, LargeFiles, large_files};
pub use listing::{Crumb, DirectoryPage, Item, Listing, Sort, SortKey};
pub use treemap::{MAX_TILES, Tile, TileContent, treemap};
