use paredit_core_cli::CommandResult;

use crate::cerror_missing_continue_format::cli::args::CerrorMissingContinueFormatReportArgs;
use crate::cerror_missing_continue_format::cli::render::print_cerror_missing_continue_format_report;
use crate::cerror_missing_continue_format::usecase::{
    build_cerror_missing_continue_format_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn cerror_missing_continue_format_report(
    args: CerrorMissingContinueFormatReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_cerror_missing_continue_format_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_cerror_missing_continue_format_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "cerror-missing-continue-format-report policy failed: {message}"
        )));
    }

    Ok(())
}
