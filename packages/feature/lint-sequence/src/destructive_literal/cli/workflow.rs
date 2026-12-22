use paredit_core_cli::CommandResult;

use crate::destructive_literal::cli::args::DestructiveLiteralReportArgs;
use crate::destructive_literal::cli::render::print_destructive_literal_report;
use crate::destructive_literal::usecase::{
    collect_destructive_literals, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn destructive_literal_report(args: DestructiveLiteralReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_destructive_literals(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_destructive_literal_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "destructive-literal-report policy failed: {message}"
        )));
    }

    Ok(())
}
