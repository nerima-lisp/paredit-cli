use paredit_core_cli::CommandResult;

use crate::defclass_slot_shadowing::cli::args::DefclassSlotShadowingReportArgs;
use crate::defclass_slot_shadowing::cli::render::print_defclass_slot_shadowing_report;
use crate::defclass_slot_shadowing::usecase::{
    build_defclass_slot_shadowing_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn defclass_slot_shadowing_report(args: DefclassSlotShadowingReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_defclass_slot_shadowing_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_defclass_slot_shadowing_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "defclass-slot-shadowing-report policy failed: {message}"
        )));
    }

    Ok(())
}
