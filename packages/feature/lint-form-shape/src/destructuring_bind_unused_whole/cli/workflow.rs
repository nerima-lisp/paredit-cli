use paredit_core_cli::CommandResult;

use crate::destructuring_bind_unused_whole::cli::args::DestructuringBindUnusedWholeReportArgs;
use crate::destructuring_bind_unused_whole::cli::render::print_destructuring_bind_unused_whole_report;
use crate::destructuring_bind_unused_whole::usecase::{
    build_destructuring_bind_unused_whole_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn destructuring_bind_unused_whole_report(
    args: DestructuringBindUnusedWholeReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_destructuring_bind_unused_whole_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_destructuring_bind_unused_whole_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "destructuring-bind-unused-whole-report policy failed: {message}"
        )));
    }

    Ok(())
}
