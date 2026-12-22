use paredit_core_cli::CommandResult;
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

use crate::stringly_typed_dispatch::cli::args::StringlyTypedDispatchReportArgs;
use crate::stringly_typed_dispatch::cli::render::print_stringly_typed_dispatch_report;
use crate::stringly_typed_dispatch::usecase::{
    build_stringly_typed_dispatch_report, evaluate_fail_on_violation_policy,
};

pub fn stringly_typed_dispatch_report(args: StringlyTypedDispatchReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_stringly_typed_dispatch_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_stringly_typed_dispatch_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "stringly-typed-dispatch-report policy failed: {message}"
        )));
    }

    Ok(())
}
