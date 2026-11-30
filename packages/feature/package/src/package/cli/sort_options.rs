use paredit_core_cli::CliResult;

use crate::error::PackageCommandError;

use crate::package::usecase as package_usecase;

use super::{
    render::print_sort_package_options_plan,
    types::{SortPackageOptionsArgs, SortPackageOptionsPlan},
};
use paredit_core_cli::shared::{read_input_and_dialect, write_file_with_rollback};

pub fn sort_package_options(args: SortPackageOptionsArgs) -> CliResult<()> {
    let (input, dialect) = read_input_and_dialect(Some(args.file.clone()), args.dialect)?;
    let usecase_plan =
        package_usecase::plan_sort_package_options(package_usecase::SortPackageOptionsRequest {
            input: &input.text,
            dialect,
            package: args.package.as_ref(),
            order: args.order.into(),
        })
        .map_err(|source| PackageCommandError::Plan {
            operation: "sort-package-options",
            path: args.file.display().to_string(),
            source,
        })?;
    let changed = usecase_plan.changed;
    let written = args.write && changed;

    if written {
        write_file_with_rollback(args.file.clone(), usecase_plan.rewritten.clone(), dialect)?;
    }

    let plan = SortPackageOptionsPlan {
        path: args.file,
        dialect,
        packages: usecase_plan.packages,
        changed,
        written,
        rewritten: usecase_plan.rewritten,
    };

    print_sort_package_options_plan(&plan, args.output)
}
