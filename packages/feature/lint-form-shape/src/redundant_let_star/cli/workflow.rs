use paredit_core_cli::CommandResult;

use crate::redundant_let_star::cli::args::RedundantLetStarReportArgs;
use crate::redundant_let_star::cli::render::print_redundant_let_star_report;
use crate::redundant_let_star::usecase::{
    build_redundant_let_star_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn redundant_let_star_report(args: RedundantLetStarReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_redundant_let_star_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_redundant_let_star_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "redundant-let-star-report policy failed: {message}"
        )));
    }

    Ok(())
}
