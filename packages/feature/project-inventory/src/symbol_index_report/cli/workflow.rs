use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::symbol_index_report::cli::args::SymbolIndexReportArgs;
use crate::symbol_index_report::cli::render::print_external_report;
use crate::symbol_index_report::usecase::{
    build_symbol_index_report, evaluate_fail_on_external_policy,
};

pub fn symbol_index_report(args: SymbolIndexReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_symbol_index_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_external_policy(args.fail_on_external, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_external_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect symbol-index policy failed: {message}"
        )));
    }

    Ok(())
}
