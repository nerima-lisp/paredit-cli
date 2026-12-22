use paredit_core_cli::CommandResult;

use crate::call_report::cli::{
    args::CallReportArgs, render::print_call_report, types::CallReportFile,
};
use crate::call_report::usecase::build_call_report;
use paredit_core_cli::shared::analyze_files_ordered_bounded;

pub fn call_report(args: CallReportArgs) -> CommandResult {
    let reports =
        analyze_files_ordered_bounded(&args.files, args.dialect, |file, dialect, tree, _| {
            let calls = build_call_report(
                tree,
                dialect,
                args.symbol.as_ref(),
                args.include_definitions,
            )?;

            Ok::<_, paredit_core_cli::CliError>(CallReportFile {
                path: file.to_path_buf(),
                dialect,
                calls,
            })
        })
        .into_iter()
        .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let call_count = reports
        .iter()
        .map(|report| report.calls.len())
        .sum::<usize>();
    print_call_report(
        &reports,
        args.symbol.as_ref(),
        args.include_definitions,
        args.output,
    )?;

    match args.require_calls {
        Some(minimum) if call_count < minimum => {
            Err(paredit_core_cli::gate::gate_failure(format!(
                "require-calls policy failed: found {call_count} call sites, required at least {minimum}"
            )))
        }
        _ => Ok(()),
    }
}
