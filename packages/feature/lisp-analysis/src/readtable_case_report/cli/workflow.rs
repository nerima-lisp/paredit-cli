use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::readtable_case_report::cli::args::ReadtableCaseReportArgs;
use crate::readtable_case_report::cli::render::print_fragile_report;
use crate::readtable_case_report::usecase::{
    build_readtable_case_report, evaluate_fail_on_fragile_policy,
};

pub fn readtable_case_report(args: ReadtableCaseReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_readtable_case_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_fragile_policy(args.fail_on_fragile, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_fragile_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect readtable-case policy failed: {message}"
        )));
    }

    Ok(())
}
