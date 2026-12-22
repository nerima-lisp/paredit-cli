use paredit_core_cli::CommandResult;

use crate::if_to_or::cli::args::IfToOrReportArgs;
use crate::if_to_or::cli::render::print_if_to_or_report;
use crate::if_to_or::usecase::{build_if_to_or_report, evaluate_fail_on_violation_policy};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn if_to_or_report(args: IfToOrReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_if_to_or_report(file, dialect, tree).map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_if_to_or_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "if-to-or-report policy failed: {message}"
        )));
    }

    Ok(())
}
