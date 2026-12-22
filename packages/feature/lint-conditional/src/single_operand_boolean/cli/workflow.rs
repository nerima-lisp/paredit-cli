use paredit_core_cli::CommandResult;

use crate::single_operand_boolean::cli::args::SingleOperandBooleanReportArgs;
use crate::single_operand_boolean::cli::render::print_single_operand_boolean_report;
use crate::single_operand_boolean::usecase::{
    build_single_operand_boolean_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn single_operand_boolean_report(args: SingleOperandBooleanReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_single_operand_boolean_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_single_operand_boolean_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "single-operand-boolean-report policy failed: {message}"
        )));
    }

    Ok(())
}
