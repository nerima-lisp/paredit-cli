use paredit_core_cli::CommandResult;

use crate::restart_case_clause_without_report::cli::args::RestartCaseClauseWithoutReportReportArgs;
use crate::restart_case_clause_without_report::cli::render::print_restart_case_clause_without_report_report;
use crate::restart_case_clause_without_report::usecase::{
    build_restart_case_clause_without_report_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn restart_case_clause_without_report_report(
    args: RestartCaseClauseWithoutReportReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_restart_case_clause_without_report_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_restart_case_clause_without_report_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "restart-case-clause-without-report-report policy failed: {message}"
        )));
    }

    Ok(())
}
