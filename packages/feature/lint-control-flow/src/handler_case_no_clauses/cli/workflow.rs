use paredit_core_cli::CommandResult;

use crate::handler_case_no_clauses::cli::args::HandlerCaseNoClausesReportArgs;
use crate::handler_case_no_clauses::cli::render::print_handler_case_no_clauses_report;
use crate::handler_case_no_clauses::usecase::{
    build_handler_case_no_clauses_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn handler_case_no_clauses_report(args: HandlerCaseNoClausesReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_handler_case_no_clauses_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_handler_case_no_clauses_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "handler-case-no-clauses-report policy failed: {message}"
        )));
    }

    Ok(())
}
