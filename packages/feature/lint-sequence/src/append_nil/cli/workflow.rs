use paredit_core_cli::CommandResult;

use crate::append_nil::cli::args::AppendNilReportArgs;
use crate::append_nil::cli::render::print_append_nil_report;
use crate::append_nil::usecase::{collect_append_nils, evaluate_fail_on_violation_policy};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn append_nil_report(args: AppendNilReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_append_nils(file, dialect, tree).map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_append_nil_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "append-nil-report policy failed: {message}"
        )));
    }

    Ok(())
}
