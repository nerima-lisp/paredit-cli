use paredit_core_cli::CommandResult;

use crate::duplicate_boolean_operands::cli::args::DuplicateBooleanOperandReportArgs;
use crate::duplicate_boolean_operands::cli::render::print_duplicate_boolean_operand_report;
use crate::duplicate_boolean_operands::usecase::{
    build_duplicate_boolean_operand_report, evaluate_fail_on_duplicate_policy,
};
use paredit_core_cli::report::analyze_files_ordered;

pub fn duplicate_boolean_operand_report(args: DuplicateBooleanOperandReportArgs) -> CommandResult {
    let reports: Vec<_> =
        analyze_files_ordered(&args.files, args.dialect, |file, dialect, tree, _| {
            build_duplicate_boolean_operand_report(file, dialect, tree)
                .map_err(paredit_core_cli::CommandFailure::from)
        })
        .into_iter()
        .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_duplicate_policy(args.fail_on_duplicate, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_duplicate_boolean_operand_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "duplicate-boolean-operand-report policy failed: {message}"
        )));
    }

    Ok(())
}
