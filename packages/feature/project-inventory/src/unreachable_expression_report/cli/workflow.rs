use paredit_core_cli::CommandResult;

use paredit_core_cli::shared::{analyze_files_ordered_bounded, expand_input_files};

use crate::unreachable_expression_report::cli::args::UnreachableExpressionReportArgs;
use crate::unreachable_expression_report::cli::render::print_unreachable_report;
use crate::unreachable_expression_report::usecase::{
    build_unreachable_expression_report, evaluate_fail_on_unreachable_policy,
};

pub fn unreachable_expression_report(args: UnreachableExpressionReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports = analyze_files_ordered_bounded(&files, args.dialect, |file, dialect, tree, _| {
        paredit_core_cli::CliResult::Ok(build_unreachable_expression_report(file, dialect, tree))
    })
    .into_iter()
    .collect::<paredit_core_cli::CliResult<Vec<_>>>()?;

    let policy = evaluate_fail_on_unreachable_policy(args.fail_on_unreachable, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_unreachable_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "inspect unreachable-expressions policy failed: {message}"
        )));
    }

    Ok(())
}
