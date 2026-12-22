use paredit_core_cli::CommandResult;

use crate::dolist_result_form_references_loop_variable::cli::args::DolistResultFormReferencesLoopVariableReportArgs;
use crate::dolist_result_form_references_loop_variable::cli::render::print_dolist_result_form_references_loop_variable_report;
use crate::dolist_result_form_references_loop_variable::usecase::{
    build_dolist_result_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn dolist_result_form_references_loop_variable_report(
    args: DolistResultFormReferencesLoopVariableReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_dolist_result_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_dolist_result_form_references_loop_variable_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "dolist-result-form-references-loop-variable-report policy failed: {message}"
        )));
    }

    Ok(())
}
