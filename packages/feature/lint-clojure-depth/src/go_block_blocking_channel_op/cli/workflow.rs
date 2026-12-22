use paredit_core_cli::CommandResult;

use crate::go_block_blocking_channel_op::cli::args::GoBlockBlockingChannelOpReportArgs;
use crate::go_block_blocking_channel_op::cli::render::print_go_block_blocking_channel_op_report;
use crate::go_block_blocking_channel_op::usecase::{
    build_go_block_blocking_channel_op_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn go_block_blocking_channel_op_report(
    args: GoBlockBlockingChannelOpReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_go_block_blocking_channel_op_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_go_block_blocking_channel_op_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "go-block-blocking-channel-op-report policy failed: {message}"
        )));
    }

    Ok(())
}
