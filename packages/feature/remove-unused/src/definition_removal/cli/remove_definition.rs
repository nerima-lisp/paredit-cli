use std::path::Path;

use paredit_core_cli::CliResult;

use super::args::RemoveDefinitionArgs;
use super::render::print_remove_definition_plan;
use crate::remove_definition::usecase::{
    DefinitionSourcePort, LoadedDefinitionSource, RemoveDefinitionRequest,
    remove_definition as execute_remove_definition,
};
use paredit_core_cli::args::DialectArg;
use paredit_core_cli::shared::{read_input_and_dialect, write_file_with_rollback};
use paredit_core_syntax::dialect::Dialect;

pub fn remove_definition(args: RemoveDefinitionArgs) -> CliResult<()> {
    let output = args.output;
    let request = RemoveDefinitionRequest {
        file: args.file,
        path: args.path,
        write: args.write,
    };
    let mut source = CliDefinitionSource {
        dialect: args.dialect,
    };
    let plan = execute_remove_definition(&mut source, request)?;
    print_remove_definition_plan(&plan, output)
}

struct CliDefinitionSource {
    dialect: Option<DialectArg>,
}

impl DefinitionSourcePort for CliDefinitionSource {
    type Error = paredit_core_cli::CliError;

    fn load(&mut self, file: &Path) -> CliResult<LoadedDefinitionSource> {
        let (input, dialect) =
            read_input_and_dialect(Some(file.to_path_buf()), self.dialect.take())?;
        Ok(LoadedDefinitionSource {
            text: input.text,
            dialect,
        })
    }

    fn write(&mut self, file: &Path, content: &str, dialect: Dialect) -> CliResult<()> {
        write_file_with_rollback(file.to_path_buf(), content.to_owned(), dialect)
    }
}
