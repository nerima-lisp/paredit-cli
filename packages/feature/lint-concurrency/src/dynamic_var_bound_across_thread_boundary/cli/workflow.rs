use paredit_core_cli::CommandResult;

use crate::dynamic_var_bound_across_thread_boundary::cli::args::DynamicVarBoundAcrossThreadBoundaryReportArgs;
use crate::dynamic_var_bound_across_thread_boundary::cli::render::print_dynamic_var_bound_across_thread_boundary_report;
use crate::dynamic_var_bound_across_thread_boundary::usecase::{
    build_dynamic_var_bound_across_thread_boundary_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn dynamic_var_bound_across_thread_boundary_report(
    args: DynamicVarBoundAcrossThreadBoundaryReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_dynamic_var_bound_across_thread_boundary_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_dynamic_var_bound_across_thread_boundary_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "dynamic-var-bound-across-thread-boundary-report policy failed: {message}"
        )));
    }

    Ok(())
}
