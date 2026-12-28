//! Document model (Intermediate Representation).
//!
//! This module defines the unified document model that serves as the
//! intermediate representation between format-specific parsers and renderers.

mod document;
mod numbering;
mod omission;
mod paragraph;
mod running;
mod style;
mod table;

pub use document::*;
pub use numbering::*;
pub use omission::*;
pub use paragraph::*;
pub(crate) use running::*;
pub use style::*;
pub use table::*;
