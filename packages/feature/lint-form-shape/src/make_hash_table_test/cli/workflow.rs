use paredit_core_cli::CommandResult;

use crate::make_hash_table_test::cli::args::MakeHashTableTestReportArgs;
use crate::make_hash_table_test::cli::render::print_make_hash_table_test_report;
use crate::make_hash_table_test::usecase::{
    build_make_hash_table_test_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn make_hash_table_test_report(args: MakeHashTableTestReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_make_hash_table_test_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_make_hash_table_test_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "make-hash-table-test-report policy failed: {message}"
        )));
    }

    Ok(())
}
