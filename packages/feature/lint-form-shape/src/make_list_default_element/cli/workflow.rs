use paredit_core_cli::CommandResult;

use crate::make_list_default_element::cli::args::MakeListDefaultElementReportArgs;
use crate::make_list_default_element::cli::render::print_make_list_default_element_report;
use crate::make_list_default_element::usecase::{
    build_make_list_default_element_report, evaluate_fail_on_violation_policy,
};
use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

pub fn make_list_default_element_report(args: MakeListDefaultElementReportArgs) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_make_list_default_element_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_make_list_default_element_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "make-list-default-element-report policy failed: {message}"
        )));
    }

    Ok(())
}
