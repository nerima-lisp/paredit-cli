use paredit_core_cli::CommandResult;

use crate::self_assignment::cli::args::SelfAssignmentReportArgs;
use crate::self_assignment::cli::render::print_self_assignment_report;
use crate::self_assignment::usecase::{
    build_self_assignment_report, evaluate_fail_on_self_assignment_policy,
};
use paredit_core_cli::report::analyze_files_ordered;

pub fn self_assignment_report(args: SelfAssignmentReportArgs) -> CommandResult {
    // Explicit files only: this command has never expanded a directory
    // argument, and the envelope does not change what it accepts.
    let reports: Vec<_> =
        analyze_files_ordered(&args.files, args.dialect, |file, dialect, tree, _| {
            build_self_assignment_report(file, dialect, tree)
                .map_err(paredit_core_cli::CommandFailure::from)
        })
        .into_iter()
        .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_self_assignment_policy(args.fail_on_self_assignment, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_self_assignment_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "self-assignment-report policy failed: {message}"
        )));
    }

    Ok(())
}
