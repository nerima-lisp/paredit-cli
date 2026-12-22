use paredit_core_cli::CommandResult;

use crate::multiple_value_list_of_values::cli::args::MultipleValueListOfValuesReportArgs;
use crate::multiple_value_list_of_values::cli::render::print_multiple_value_list_of_values_report;
use crate::multiple_value_list_of_values::usecase::{
    build_multiple_value_list_of_values_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn multiple_value_list_of_values_report(
    args: MultipleValueListOfValuesReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_multiple_value_list_of_values_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_multiple_value_list_of_values_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "multiple-value-list-of-values-report policy failed: {message}"
        )));
    }

    Ok(())
}
