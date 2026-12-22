use super::args::ImpactReportArgs;
use super::render::print_impact_report;
use crate::impact_report::domain::ImpactRiskLevel as ApplicationImpactRiskLevel;
use crate::impact_report::domain::{
    ImpactReportFile, ImpactReportPolicyOptions, ImpactReportSource, build_impact_reports,
    evaluate_impact_report_policy, impact_risks, impact_status_counts, summarize_impact_reports,
};
use paredit_core_cli::args::DialectArg;
use paredit_core_cli::shared::analyze_files_ordered_bounded;
use paredit_core_cli::{CliResult, CommandResult};
use paredit_core_syntax::sexpr::SymbolName;
use std::path::PathBuf;

pub fn impact_report(args: ImpactReportArgs) -> CommandResult {
    let reports = collect_impact_reports(&args.files, args.dialect, &args.symbol)?;
    let summary = summarize_impact_reports(&reports);
    let by_status = impact_status_counts(&reports);
    let risks = impact_risks(
        summary.definition_count,
        summary.inbound_edge_count,
        summary.non_call_reference_count,
        &by_status,
    );
    let risk_level = risks
        .iter()
        .map(|risk| risk.level)
        .max()
        .unwrap_or(ApplicationImpactRiskLevel::Info);
    let policy = evaluate_impact_report_policy(
        ImpactReportPolicyOptions::new(
            args.fail_on_risk_level.map(Into::into),
            args.require_definitions,
            args.require_references,
            args.require_calls,
        )
        .map_err(|message| paredit_core_cli::ArgumentError::FlagCombination { message })?,
        &summary,
        risk_level,
    );

    print_impact_report(&reports, &args.symbol, &policy, args.output)?;
    if !policy.passed {
        let policy_message = policy.violations.join("; ");
        return Err(paredit_core_cli::gate::gate_failure(format!(
            "impact-report policy failed: {policy_message}"
        )));
    }
    Ok(())
}

pub fn collect_impact_reports(
    files: &[PathBuf],
    dialect_override: Option<DialectArg>,
    symbol: &SymbolName,
) -> CliResult<Vec<ImpactReportFile>> {
    let sources = load_impact_sources(files, dialect_override)?;
    Ok(build_impact_reports(&sources, symbol)?)
}

pub fn load_impact_sources(
    files: &[PathBuf],
    dialect_override: Option<DialectArg>,
) -> CliResult<Vec<ImpactReportSource>> {
    analyze_files_ordered_bounded(files, dialect_override, |file, dialect, tree, _| {
        Ok::<_, paredit_core_cli::CliError>(ImpactReportSource {
            path: file.to_path_buf(),
            dialect,
            tree: tree.clone(),
        })
    })
    .into_iter()
    .collect()
}
