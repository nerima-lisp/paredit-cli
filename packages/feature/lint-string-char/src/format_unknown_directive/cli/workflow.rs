use paredit_core_cli::CommandResult;

use crate::format_unknown_directive::cli::args::FormatUnknownDirectiveReportArgs;
use crate::format_unknown_directive::cli::render::print_format_unknown_directive_report;
use crate::format_unknown_directive::usecase::{
    build_format_unknown_directive_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn format_unknown_directive_report(args: FormatUnknownDirectiveReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_format_unknown_directive_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_format_unknown_directive_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "format-unknown-directive-report policy failed: {message}"
        )));
    }

    Ok(())
}
