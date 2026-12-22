use paredit_core_cli::CommandResult;

use crate::loop_collect_into_immediately_returned::cli::args::LoopCollectIntoImmediatelyReturnedReportArgs;
use crate::loop_collect_into_immediately_returned::cli::render::print_loop_collect_into_immediately_returned_report;
use crate::loop_collect_into_immediately_returned::usecase::{
    build_loop_collect_into_immediately_returned_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn loop_collect_into_immediately_returned_report(
    args: LoopCollectIntoImmediatelyReturnedReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_loop_collect_into_immediately_returned_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_loop_collect_into_immediately_returned_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "loop-collect-into-immediately-returned-report policy failed: {message}"
        )));
    }

    Ok(())
}
