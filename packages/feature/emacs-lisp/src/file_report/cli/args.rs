use std::path::PathBuf;

use clap::Args;

use paredit_core_cli::args::{DialectArg, OutputFormat};

#[derive(Debug, Args)]
pub struct EmacsLispFileReportArgs {
    /// Files to scan.
    #[arg(required = true)]
    pub(crate) files: Vec<PathBuf>,
    /// Override extension-based dialect detection for every file.
    #[arg(long)]
    pub(crate) dialect: Option<DialectArg>,
    /// Exit with failure when a file has no lexical-binding setting on its first line.
    #[arg(long)]
    pub(crate) fail_on_missing_lexical_binding: bool,
    /// Output format for agent consumption.
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    pub(crate) output: OutputFormat,
}
