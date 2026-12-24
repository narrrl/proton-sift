//! The index of a Drive, and what can be read from it.
//!
//! Knows nothing about the network, storage or any user interface.

mod action;
mod alike;
mod category;
mod chunks;
mod demo;
mod duplicates;
mod format;
mod index;
mod map;
mod overview;

pub use action::{
    Action, CopySet, Item, Outcome, Question, Seen, Skipped, TrashPage, Trashed, Versions,
    check_name,
};
pub use category::Category;
pub use chunks::{Chunk, Offer, Reason};
pub use duplicates::{Duplicates, DuplicatesPage, FileCopy};
pub use format::{count, human_bytes, incomplete};
pub use index::{Entry, FileInfo, Id, Index, Kind, Platform, Quota, Root, RootKind, Total};
pub use map::{Rect, Tile};
pub use overview::{CategoryUse, Overview, RootUse};
