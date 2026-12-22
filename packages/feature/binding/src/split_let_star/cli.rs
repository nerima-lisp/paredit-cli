use crate::split_let_star::usecase::{SplitLetStarPlan, SplitLetStarRequest, plan_split_let_star};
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
pub struct SplitLetStarArgs {
    #[arg(short, long)]
    file: Option<PathBuf>,
    #[arg(long)]
    dialect: Option<DialectArg>,
    #[arg(long)]
    path: Path,
    #[arg(long)]
    binding_index: usize,
    #[arg(long)]
    write: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    output: OutputFormat,
}

pub fn split_let_star(args: SplitLetStarArgs) -> CliResult<()> {
    if args.write && args.file.is_none() {
        return Err(paredit_core_cli::ArgumentError::WriteRequiresFile.into());
    }
    let (input, dialect, _) = read_input_dialect_and_tree(args.file.clone(), args.dialect)?;
    let plan = plan_split_let_star(SplitLetStarRequest {
        input: &input.text,
        dialect,
        path: args.path,
        binding_index: args.binding_index,
    })?;
    let written = args.write && plan.changed;
    if written {
        let file = require_output_file(input.file.as_ref())?;
        write_file_with_rollback(file.clone(), plan.rewritten.clone(), dialect)?;
    }
    print_plan(&plan, written, args.output)
}

fn print_plan(plan: &SplitLetStarPlan, written: bool, output: OutputFormat) -> CliResult<()> {
    match output {
        OutputFormat::Text => {
            println!("dialect\t{}", plan.dialect.label());
            println!("path\t{}", safe_text!(plan.path));
            println!("binding_index\t{}", plan.binding_index);
            println!("outer_binding_count\t{}", plan.outer_binding_count);
            println!("inner_binding_count\t{}", plan.inner_binding_count);
            println!("changed\t{}", plan.changed);
            println!("written\t{written}");
        }
        OutputFormat::Json => println!(
            "{}",
            paredit_core_cli::runtime::report_json(&json!({
                "dialect": plan.dialect.label(), "path": plan.path.to_string(),
                "form_span": { "start": plan.form_span.start().get(), "end": plan.form_span.end().get() },
                "binding_index": plan.binding_index, "outer_binding_count": plan.outer_binding_count,
                "inner_binding_count": plan.inner_binding_count, "changed": plan.changed,
                "written": written, "rewritten": plan.rewritten,
            }))?
        ),
    }
    Ok(())
}
