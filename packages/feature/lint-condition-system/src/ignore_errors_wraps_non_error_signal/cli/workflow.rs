use paredit_core_cli::CommandResult;

use crate::ignore_errors_wraps_non_error_signal::cli::args::IgnoreErrorsWrapsNonErrorSignalReportArgs;
use crate::ignore_errors_wraps_non_error_signal::cli::render::print_ignore_errors_wraps_non_error_signal_report;
use crate::ignore_errors_wraps_non_error_signal::usecase::{
    build_ignore_errors_wraps_non_error_signal_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn ignore_errors_wraps_non_error_signal_report(
    args: IgnoreErrorsWrapsNonErrorSignalReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_ignore_errors_wraps_non_error_signal_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_ignore_errors_wraps_non_error_signal_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "ignore-errors-wraps-non-error-signal-report policy failed: {message}"
        )));
    }

    Ok(())
}
