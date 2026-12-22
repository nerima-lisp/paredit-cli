use paredit_core_cli::CommandResult;

use crate::redundant_prog1::cli::args::RedundantProg1ReportArgs;
use crate::redundant_prog1::cli::render::print_redundant_prog1_report;
use crate::redundant_prog1::usecase::{
    build_redundant_prog1_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn redundant_prog1_report(args: RedundantProg1ReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_redundant_prog1_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_redundant_prog1_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "redundant-prog1-report policy failed: {message}"
        )));
    }

    Ok(())
}
