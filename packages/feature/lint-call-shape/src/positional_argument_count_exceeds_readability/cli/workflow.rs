use paredit_core_cli::CommandResult;
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

use crate::positional_argument_count_exceeds_readability::cli::args::PositionalArgumentCountReportArgs;
use crate::positional_argument_count_exceeds_readability::cli::render::print_positional_argument_count_report;
use crate::positional_argument_count_exceeds_readability::usecase::{
    build_positional_argument_count_report, evaluate_fail_on_violation_policy,
};

pub fn positional_argument_count_report(args: PositionalArgumentCountReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_positional_argument_count_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_positional_argument_count_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "positional-argument-count-exceeds-readability-report policy failed: {message}"
        )));
    }

    Ok(())
}
