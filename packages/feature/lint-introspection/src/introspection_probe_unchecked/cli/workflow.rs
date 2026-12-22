use paredit_core_cli::CommandResult;

use paredit_core_cli::report::analyze_files_ordered;
use paredit_core_cli::shared::expand_input_files;

use crate::introspection_probe_unchecked::cli::args::IntrospectionProbeUncheckedReportArgs;
use crate::introspection_probe_unchecked::cli::render::print_introspection_probe_unchecked_report;
use crate::introspection_probe_unchecked::usecase::{
    build_introspection_probe_unchecked_report, evaluate_fail_on_violation_policy,
};

pub fn introspection_probe_unchecked_report(
    args: IntrospectionProbeUncheckedReportArgs,
) -> CommandResult {
    let files = expand_input_files(&args.files, args.dialect)?;

    let reports: Vec<_> = analyze_files_ordered(&files, args.dialect, |file, dialect, tree, _| {
        build_introspection_probe_unchecked_report(file, dialect, tree)
            .map_err(paredit_core_cli::CommandFailure::from)
    })
    .into_iter()
    .collect::<Result<_, _>>()?;

    let policy = evaluate_fail_on_violation_policy(args.fail_on_violation, &reports);
    let passed = policy.passed;
    let message = policy.violations.join("; ");

    print_introspection_probe_unchecked_report(&reports, &policy, args.output, args.verbosity)?;

    if !passed {
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "introspection-probe-unchecked-report policy failed: {message}"
        )));
    }

    Ok(())
}
