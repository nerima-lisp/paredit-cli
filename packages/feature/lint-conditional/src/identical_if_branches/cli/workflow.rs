use paredit_core_cli::CommandResult;

use crate::identical_if_branches::cli::args::IdenticalIfBranchReportArgs;
use crate::identical_if_branches::cli::render::print_identical_if_branch_report;
use crate::identical_if_branches::usecase::{
    build_identical_if_branch_report, evaluate_fail_on_identical_policy,
};
use paredit_core_cli::report::analyze_files_ordered;

pub fn identical_if_branch_report(args: IdenticalIfBranchReportArgs) -> CommandResult {
    let reports: Vec<_> =
        analyze_files_ordered(&args.files, args.dialect, |file, dialect, tree, _| {
            build_identical_if_branch_report(file, dialect, tree)
                .map_err(paredit_core_cli::CommandFailure::from)
        })
        .into_iter()
        .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_identical_policy(args.fail_on_identical, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_identical_if_branch_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "identical-if-branch-report policy failed: {message}"
        )));
    }

    Ok(())
}
