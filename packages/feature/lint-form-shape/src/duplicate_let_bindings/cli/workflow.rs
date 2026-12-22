use paredit_core_cli::CommandResult;

use crate::duplicate_let_bindings::cli::args::DuplicateLetBindingReportArgs;
use crate::duplicate_let_bindings::cli::render::print_duplicate_let_binding_report;
use crate::duplicate_let_bindings::usecase::{
    build_duplicate_let_binding_report, evaluate_fail_on_duplicate_policy,
};
use paredit_core_cli::report::analyze_files_ordered;

pub fn duplicate_let_binding_report(args: DuplicateLetBindingReportArgs) -> CommandResult {
    let reports: Vec<_> =
        analyze_files_ordered(&args.files, args.dialect, |file, dialect, tree, _| {
            build_duplicate_let_binding_report(file, dialect, tree)
                .map_err(paredit_core_cli::CommandFailure::from)
        })
        .into_iter()
        .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_duplicate_policy(args.fail_on_duplicate, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_duplicate_let_binding_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "duplicate-let-binding-report policy failed: {message}"
        )));
    }

    Ok(())
}
