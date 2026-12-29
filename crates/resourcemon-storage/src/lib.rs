//! Readings on disk: a database with recent samples and one-minute trends, and files with incidents.
//!
//! All of it is optional. When it fails, the application goes on with the readings in memory.

mod database;
mod recording;
mod storage;

mod merge;

pub use database::{Bounds, Kinds};
pub use recording::{Header, MAX_EVENTS, Recording, replace};
pub use storage::{FILE, Growing, KEPT_DAYS, Kept, Reader, Storage, USAGE_DAYS, background, size};
