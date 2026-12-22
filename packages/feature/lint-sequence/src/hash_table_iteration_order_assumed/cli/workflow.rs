use paredit_core_cli::CommandResult;

use crate::hash_table_iteration_order_assumed::cli::args::HashTableIterationOrderAssumedReportArgs;
use crate::hash_table_iteration_order_assumed::cli::render::print_hash_table_iteration_order_assumed_report;
use crate::hash_table_iteration_order_assumed::usecase::{
    collect_hash_order_assumptions, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn hash_table_iteration_order_assumed_report(
    args: HashTableIterationOrderAssumedReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_hash_order_assumptions(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_hash_table_iteration_order_assumed_report(
        &reports,
        &policy,
        args.output,
        args.verbosity,
    )?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "hash-table-iteration-order-assumed-report policy failed: {message}"
        )));
    }

    Ok(())
}
