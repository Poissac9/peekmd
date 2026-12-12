//! PeekMD core. No UI code lives here; everything is unit-tested.
pub mod mdfmt;
pub mod document;
pub mod encoding;
pub mod highlight;
pub mod line_ending;
pub mod mapped;
pub mod search;
pub mod undo;

pub use document::{Document, Storage};
pub use encoding::TextEncoding;
pub use line_ending::LineEnding;
pub use undo::{EditKind, Selection};
