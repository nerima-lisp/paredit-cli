pub mod json;
pub mod text;

use super::super::types::execute::WorkspaceRefactorExecute;
use paredit_core_cli::CliResult;
use paredit_core_cli::args::OutputFormat;

pub fn print_workspace_refactor_execute(
    execution: &WorkspaceRefactorExecute,
    output: OutputFormat,
    command: &str,
) -> CliResult<()> {
    match output {
        OutputFormat::Text => text::print_workspace_refactor_execute_text(execution, command),
        OutputFormat::Json => json::print_workspace_refactor_execute_json(execution, command),
    }
}
