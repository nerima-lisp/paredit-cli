use paredit_core_cli::CommandResult;

use crate::cons_to_list::cli::args::ConsToListReportArgs;
use crate::cons_to_list::cli::render::print_cons_to_list_report;
use crate::cons_to_list::usecase::{collect_cons_to_lists, evaluate_fail_on_violation_policy};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn cons_to_list_report(args: ConsToListReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_cons_to_lists(file, dialect, tree).map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_cons_to_list_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "cons-to-list-report policy failed: {message}"
        )));
    }

    Ok(())
}
