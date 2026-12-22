use paredit_core_cli::CommandResult;

use crate::define_condition_missing_report_for_error_type::cli::args::DefineConditionMissingReportForErrorTypeReportArgs;
use crate::define_condition_missing_report_for_error_type::cli::render::print_define_condition_missing_report_for_error_type_report;
use crate::define_condition_missing_report_for_error_type::usecase::{
    build_define_condition_missing_report_for_error_type_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn define_condition_missing_report_for_error_type_report(
    args: DefineConditionMissingReportForErrorTypeReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_define_condition_missing_report_for_error_type_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_define_condition_missing_report_for_error_type_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "define-condition-missing-report-for-error-type-report policy failed: {message}"
        )));
    }

    Ok(())
}
