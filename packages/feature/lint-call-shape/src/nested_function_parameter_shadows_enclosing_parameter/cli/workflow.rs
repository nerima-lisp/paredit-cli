use paredit_core_cli::CommandResult;
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

use crate::nested_function_parameter_shadows_enclosing_parameter::cli::args::NestedParameterShadowReportArgs;
use crate::nested_function_parameter_shadows_enclosing_parameter::cli::render::print_nested_parameter_shadow_report;
use crate::nested_function_parameter_shadows_enclosing_parameter::usecase::{
    build_nested_parameter_shadow_report, evaluate_fail_on_violation_policy,
};

pub fn nested_parameter_shadow_report(args: NestedParameterShadowReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_nested_parameter_shadow_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_nested_parameter_shadow_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "nested-function-parameter-shadows-enclosing-parameter-report policy failed: {message}"
        )));
    }

    Ok(())
}
