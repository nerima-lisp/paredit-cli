//! Filesystem adapters for the editor application service.

use std::io;
use std::path::Path;

use super::usecase::DocumentStore;

/// The production document store used by the terminal editor.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileDocumentStore;

impl DocumentStore for FileDocumentStore {
    fn load(&self, path: &Path) -> io::Result<String> {
        paredit_core_cli::shared::read_file_or_empty(path)
            .map(|(input, _)| input.text)
            .map_err(io::Error::other)
    }

    fn save(&self, path: &Path, text: &str) -> io::Result<()> {
        paredit_core_safety::authority::current()
            .check(
                paredit_core_safety::authority::CommandEffect::SourceWrite,
                None,
            )
            .map_err(|error| {
                io::Error::new(io::ErrorKind::PermissionDenied, format!("{error:?}"))
            })?;
        paredit_core_cli::shared::write_artifact_with_rollback(path.to_owned(), text.to_owned())
            .map_err(io::Error::other)
    }
}
