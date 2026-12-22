use paredit_core_cli::CommandResult;

use crate::single_value_bind::cli::args::SingleValueBindReportArgs;
use crate::single_value_bind::cli::render::print_single_value_bind_report;
use crate::single_value_bind::usecase::{
    build_single_value_bind_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn single_value_bind_report(args: SingleValueBindReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_single_value_bind_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_single_value_bind_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "single-value-bind-report policy failed: {message}"
        )));
    }

    Ok(())
}
