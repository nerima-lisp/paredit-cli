use paredit_core_cli::CommandResult;

use crate::define_condition_empty_superclass_list::cli::args::DefineConditionEmptySuperclassListReportArgs;
use crate::define_condition_empty_superclass_list::cli::render::print_define_condition_empty_superclass_list_report;
use crate::define_condition_empty_superclass_list::usecase::{
    build_define_condition_empty_superclass_list_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn define_condition_empty_superclass_list_report(
    args: DefineConditionEmptySuperclassListReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_define_condition_empty_superclass_list_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_define_condition_empty_superclass_list_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "define-condition-empty-superclass-list-report policy failed: {message}"
        )));
    }

    Ok(())
}
