#![doc = include_str!("../README.org")]

pub mod basic_edit;
pub mod editor;
pub mod kill_ring_report;
pub mod writability_report;

pub use editor::domain::{Cursor, TextBuffer};
pub use editor::infrastructure::FileDocumentStore;
pub use editor::usecase::{ActionResult, DocumentStore, EditorAction, EditorError, EditorSession};
