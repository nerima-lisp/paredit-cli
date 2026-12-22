use paredit_core_cli::CommandResult;

use crate::nested_get_chain::cli::args::NestedGetChainReportArgs;
use crate::nested_get_chain::cli::render::print_nested_get_chain_report;
use crate::nested_get_chain::usecase::{collect_get_chains, evaluate_fail_on_violation_policy};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn nested_get_chain_report(args: NestedGetChainReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        collect_get_chains(file, dialect, tree).map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_nested_get_chain_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "nested-get-chain-report policy failed: {message}"
        )));
    }

    Ok(())
}
