use paredit_core_cli::CommandResult;

use crate::lock_acquired_not_released::cli::args::LockAcquiredNotReleasedReportArgs;
use crate::lock_acquired_not_released::cli::render::print_lock_acquired_not_released_report;
use crate::lock_acquired_not_released::usecase::{
    build_lock_acquired_not_released_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn lock_acquired_not_released_report(args: LockAcquiredNotReleasedReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_lock_acquired_not_released_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_lock_acquired_not_released_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "lock-acquired-not-released-report policy failed: {message}"
        )));
    }

    Ok(())
}
