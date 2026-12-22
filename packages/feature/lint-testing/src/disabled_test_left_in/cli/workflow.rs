use paredit_core_cli::CommandResult;

use crate::disabled_test_left_in::cli::args::DisabledTestLeftInReportArgs;
use crate::disabled_test_left_in::cli::render::print_disabled_test_left_in_report;
use crate::disabled_test_left_in::usecase::{
    build_disabled_test_left_in_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn disabled_test_left_in_report(args: DisabledTestLeftInReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_disabled_test_left_in_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_disabled_test_left_in_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "disabled-test-left-in-report policy failed: {message}"
        )));
    }

    Ok(())
}
