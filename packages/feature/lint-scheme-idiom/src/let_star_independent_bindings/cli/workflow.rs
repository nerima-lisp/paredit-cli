use paredit_core_cli::CommandResult;

use crate::let_star_independent_bindings::cli::args::LetStarIndependentBindingsReportArgs;
use crate::let_star_independent_bindings::cli::render::print_let_star_independent_bindings_report;
use crate::let_star_independent_bindings::usecase::{
    build_let_star_independent_bindings_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn let_star_independent_bindings_report(
    args: LetStarIndependentBindingsReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_let_star_independent_bindings_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_let_star_independent_bindings_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "scheme-let-star-independent-bindings-report policy failed: {message}"
        )));
    }

    Ok(())
}
