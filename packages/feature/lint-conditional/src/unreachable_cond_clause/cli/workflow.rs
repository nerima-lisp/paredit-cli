use paredit_core_cli::CommandResult;

use crate::unreachable_cond_clause::cli::args::UnreachableCondClauseReportArgs;
use crate::unreachable_cond_clause::cli::render::print_unreachable_cond_clause_report;
use crate::unreachable_cond_clause::usecase::{
    build_unreachable_cond_clause_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn unreachable_cond_clause_report(args: UnreachableCondClauseReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_unreachable_cond_clause_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_unreachable_cond_clause_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "unreachable-cond-clause-report policy failed: {message}"
        )));
    }

    Ok(())
}
