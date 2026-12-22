use paredit_core_cli::CommandResult;

use crate::with_open_file_redundant_direction_default::cli::args::WithOpenFileRedundantDirectionDefaultReportArgs;
use crate::with_open_file_redundant_direction_default::cli::render::print_with_open_file_redundant_direction_default_report;
use crate::with_open_file_redundant_direction_default::usecase::{
    build_with_open_file_redundant_direction_default_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn with_open_file_redundant_direction_default_report(
    args: WithOpenFileRedundantDirectionDefaultReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_with_open_file_redundant_direction_default_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_with_open_file_redundant_direction_default_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "with-open-file-redundant-direction-default-report policy failed: {message}"
        )));
    }

    Ok(())
}
