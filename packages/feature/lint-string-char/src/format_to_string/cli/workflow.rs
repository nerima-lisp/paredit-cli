use paredit_core_cli::CommandResult;

use crate::format_to_string::cli::args::FormatToStringReportArgs;
use crate::format_to_string::cli::render::print_format_to_string_report;
use crate::format_to_string::usecase::{
    build_format_to_string_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn format_to_string_report(args: FormatToStringReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_format_to_string_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_format_to_string_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "format-to-string-report policy failed: {message}"
        )));
    }

    Ok(())
}
