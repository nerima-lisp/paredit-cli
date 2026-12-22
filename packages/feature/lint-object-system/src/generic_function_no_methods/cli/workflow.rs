use paredit_core_cli::CommandResult;

use crate::generic_function_no_methods::cli::args::GenericFunctionNoMethodsReportArgs;
use crate::generic_function_no_methods::cli::render::print_generic_function_no_methods_report;
use crate::generic_function_no_methods::usecase::{
    build_generic_function_no_methods_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn generic_function_no_methods_report(
    args: GenericFunctionNoMethodsReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_generic_function_no_methods_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_generic_function_no_methods_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "generic-function-no-methods-report policy failed: {message}"
        )));
    }

    Ok(())
}
