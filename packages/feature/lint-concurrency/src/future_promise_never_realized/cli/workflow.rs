use paredit_core_cli::CommandResult;

use crate::future_promise_never_realized::cli::args::FuturePromiseNeverRealizedReportArgs;
use crate::future_promise_never_realized::cli::render::print_future_promise_never_realized_report;
use crate::future_promise_never_realized::usecase::{
    build_future_promise_never_realized_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn future_promise_never_realized_report(
    args: FuturePromiseNeverRealizedReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_future_promise_never_realized_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_future_promise_never_realized_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "future-promise-never-realized-report policy failed: {message}"
        )));
    }

    Ok(())
}
