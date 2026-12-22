use paredit_core_cli::CommandResult;

use crate::thread_spawned_without_error_handler::cli::args::ThreadSpawnedWithoutErrorHandlerReportArgs;
use crate::thread_spawned_without_error_handler::cli::render::print_thread_spawned_without_error_handler_report;
use crate::thread_spawned_without_error_handler::usecase::{
    build_thread_spawned_without_error_handler_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn thread_spawned_without_error_handler_report(
    args: ThreadSpawnedWithoutErrorHandlerReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_thread_spawned_without_error_handler_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_thread_spawned_without_error_handler_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "thread-spawned-without-error-handler-report policy failed: {message}"
        )));
    }

    Ok(())
}
