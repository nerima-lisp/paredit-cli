use crate::remove_unused_control::domain::{
    RemoveUnusedControlPlan, RemoveUnusedControlRequest, plan_remove_unused_block,
    plan_remove_unused_tag,
};
use clap::Args;
use paredit_core_cli::CliResult;
use paredit_core_cli::args::DialectArg;
use paredit_core_cli::args::OutputFormat;
use paredit_core_cli::safe_text;
use paredit_core_cli::shared::read_input_dialect_and_tree;
use paredit_core_cli::shared::require_output_file;
use paredit_core_cli::shared::write_file_with_rollback;
use paredit_core_syntax::sexpr::Path;
use serde_json::json;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct RemoveUnusedBlockArgs {
    #[command(flatten)]
    common: RemoveUnusedControlArgs,
}
#[derive(Debug, Args)]
pub struct RemoveUnusedTagArgs {
    #[command(flatten)]
    common: RemoveUnusedControlArgs,
}
#[derive(Debug, Args)]
struct RemoveUnusedControlArgs {
    #[arg(short, long)]
    file: Option<PathBuf>,
    #[arg(long)]
    dialect: Option<DialectArg>,
    #[arg(long)]
    path: Path,
    #[arg(long)]
    name: String,
    #[arg(long)]
    write: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    output: OutputFormat,
}
pub fn remove_unused_block(args: RemoveUnusedBlockArgs) -> CliResult<()> {
    run(args.common, plan_remove_unused_block)
}
pub fn remove_unused_tag(args: RemoveUnusedTagArgs) -> CliResult<()> {
    run(args.common, plan_remove_unused_tag)
}
fn run(
    args: RemoveUnusedControlArgs,
    // The planner carries this package's typed refusal; `?` widens it into
    // the anyhow result this presentation layer shares with the CLI's own
    // I/O failures and the gate marker.
    planner: fn(
        RemoveUnusedControlRequest<'_>,
    ) -> crate::error::RemoveUnusedResult<RemoveUnusedControlPlan>,
) -> CliResult<()> {
    if args.write && args.file.is_none() {
        return Err(paredit_core_cli::ArgumentError::WriteRequiresFile.into());
    }
    let (input, dialect, _) = read_input_dialect_and_tree(args.file.clone(), args.dialect)?;
    let plan = planner(RemoveUnusedControlRequest {
        input: &input.text,
        dialect,
        path: args.path,
        name: args.name,
    })?;
    let written = args.write && plan.changed;
    if written {
        let file = require_output_file(input.file.as_ref())?;
        write_file_with_rollback(file.clone(), plan.rewritten.clone(), dialect)?;
    }
    match args.output {
        OutputFormat::Text => {
            println!("dialect\t{}", plan.dialect.label());
            println!("path\t{}", safe_text!(plan.path));
            println!("reference_count\t{}", plan.reference_count);
            println!("changed\t{}", plan.changed);
            println!("written\t{written}");
        }
        OutputFormat::Json => println!(
            "{}",
            paredit_core_cli::runtime::report_json(
                &json!({ "dialect": plan.dialect.label(), "path": plan.path.to_string(), "form_span": { "start": plan.form_span.start().get(), "end": plan.form_span.end().get() }, "reference_count": plan.reference_count, "changed": plan.changed, "written": written, "rewritten": plan.rewritten })
            )?
        ),
    }
    Ok(())
}
