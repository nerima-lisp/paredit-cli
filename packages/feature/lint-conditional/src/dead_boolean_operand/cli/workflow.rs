use paredit_core_cli::CommandResult;

use crate::dead_boolean_operand::cli::args::DeadBooleanOperandReportArgs;
use crate::dead_boolean_operand::cli::render::print_dead_boolean_operand_report;
use crate::dead_boolean_operand::usecase::{
    build_dead_boolean_operand_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;

pub fn dead_boolean_operand_report(args: DeadBooleanOperandReportArgs) -> CommandResult {
    let reports: Vec<_> =
        analyze_files_ordered(&args.files, args.dialect, |file, dialect, tree, _| {
            build_dead_boolean_operand_report(file, dialect, tree)
                .map_err(paredit_core_cli::CommandFailure::from)
        })
        .into_iter()
        .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_dead_boolean_operand_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "dead-boolean-operand-report policy failed: {message}"
        )));
    }

    Ok(())
}
