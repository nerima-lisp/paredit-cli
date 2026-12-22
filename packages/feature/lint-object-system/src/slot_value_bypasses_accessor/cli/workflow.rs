use paredit_core_cli::CommandResult;

use crate::slot_value_bypasses_accessor::cli::args::SlotValueBypassesAccessorReportArgs;
use crate::slot_value_bypasses_accessor::cli::render::print_slot_value_bypasses_accessor_report;
use crate::slot_value_bypasses_accessor::usecase::{
    build_slot_value_bypasses_accessor_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn slot_value_bypasses_accessor_report(
    args: SlotValueBypassesAccessorReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_slot_value_bypasses_accessor_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_slot_value_bypasses_accessor_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "slot-value-bypasses-accessor-report policy failed: {message}"
        )));
    }

    Ok(())
}
