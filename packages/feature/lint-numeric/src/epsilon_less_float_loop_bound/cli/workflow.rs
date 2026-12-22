use paredit_core_cli::CommandResult;

use crate::epsilon_less_float_loop_bound::cli::args::EpsilonLessFloatLoopBoundReportArgs;
use crate::epsilon_less_float_loop_bound::cli::render::print_epsilon_less_float_loop_bound_report;
use crate::epsilon_less_float_loop_bound::usecase::{
    build_epsilon_less_float_loop_bound_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn epsilon_less_float_loop_bound_report(
    args: EpsilonLessFloatLoopBoundReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_epsilon_less_float_loop_bound_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_epsilon_less_float_loop_bound_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "epsilon-less-float-loop-bound-report policy failed: {message}"
        )));
    }

    Ok(())
}
