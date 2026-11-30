use paredit_core_cli::CliResult;

use crate::error::PackageCommandError;

use crate::package::usecase as package_usecase;

use super::{
    render::print_sort_package_exports_plan,
    types::{SortPackageExportsArgs, SortPackageExportsPlan},
};
use paredit_core_cli::shared::{read_input_and_dialect, write_file_with_rollback};

pub fn sort_package_exports(args: SortPackageExportsArgs) -> CliResult<()> {
    let (input, dialect) = read_input_and_dialect(Some(args.file.clone()), args.dialect)?;
    let usecase_plan =
        package_usecase::plan_sort_package_exports(package_usecase::SortPackageExportsRequest {
            input: &input.text,
            dialect,
            package: args.package.as_ref(),
        })
        .map_err(|source| PackageCommandError::Plan {
            operation: "sort-package-exports",
            path: args.file.display().to_string(),
            source,
        })?;
    let changed = usecase_plan.changed;
    let written = args.write && changed;

    if written {
        write_file_with_rollback(args.file.clone(), usecase_plan.rewritten.clone(), dialect)?;
    }

    let plan = SortPackageExportsPlan {
        path: args.file,
        dialect,
        exports: usecase_plan.exports,
        changed,
        written,
        rewritten: usecase_plan.rewritten,
    };

    print_sort_package_exports_plan(&plan, args.output)
}
