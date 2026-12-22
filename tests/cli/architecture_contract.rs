//! The architecture rules the package split exists to enforce.
//!
//! Each test guards a property that
//! is invisible until it is already broken: a package with no README, a core
//! package that has grown a dependency on a feature, `clap` leaking out of a
//! `cli` module, or a member that silently opted out of `unsafe_code = "deny"`.
//!
//! They read `Cargo.toml` and source as text on purpose. `cargo metadata` would
//! be more precise and would also mean these tests could not run in the Nix
//! sandbox without the whole dependency graph.

use std::fs;
use std::path::{Path, PathBuf};

#[path = "architecture_contract/domain_dependencies.rs"]
mod domain_dependencies;

/// Every `packages/*/*` directory that has a `Cargo.toml`.
fn workspace_members() -> Vec<PathBuf> {
    let mut members = Vec::new();
    for kind in ["core", "feature", "dev"] {
        let entries = fs::read_dir(format!("packages/{kind}"))
            .unwrap_or_else(|error| panic!("cannot read packages/{kind}: {error}"));
        for entry in entries.flatten() {
            if entry.path().join("Cargo.toml").is_file() {
                members.push(entry.path());
            }
        }
    }
    members.sort();
    members
}

#[test]
fn domain_never_imports_usecase() {
    let offenders = domain_dependencies::inspect(&workspace_members());
    assert!(
        offenders.is_empty(),
        "domain references usecase: {offenders:?}"
    );
}

#[test]
fn non_aggregating_cli_slices_do_not_live_in_root() {
    for slice in [
        "basic_edit",
        "kill_ring_report",
        "dependency_report",
        "emacs_lisp_file_report",
        "add_ignore_declaration",
        "writability_report",
    ] {
        let root = Path::new("src/presentation/cli");
        assert!(
            !root.join(slice).exists() && !root.join(format!("{slice}.rs")).exists(),
            "non-aggregating CLI slice {slice} belongs in its feature package"
        );
    }
    assert!(Path::new("src/presentation/cli/analysis_report").is_dir());
}

fn rust_sources(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Every package documents its boundary.
#[test]
fn every_workspace_package_documents_itself() {
    let members = workspace_members();
    assert!(
        members.len() >= 20,
        "expected the split to have produced at least 20 members, found {}",
        members.len()
    );

    for member in &members {
        let manifest_path = member.join("Cargo.toml");
        let manifest = fs::read_to_string(&manifest_path).expect("read member manifest");

        let name = manifest
            .lines()
            .find_map(|line| line.strip_prefix("name = \""))
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_else(|| panic!("{} has no name", manifest_path.display()));

        assert!(
            manifest.contains("readme = \"README.org\""),
            "{} must declare readme = \"README.org\"",
            manifest_path.display()
        );

        let readme_path = member.join("README.org");
        let readme = fs::read_to_string(&readme_path)
            .unwrap_or_else(|_| panic!("{} is missing", readme_path.display()));

        let heading = readme.lines().next().unwrap_or_default();
        assert_eq!(
            heading,
            format!("#+TITLE: {name}"),
            "{}'s first heading must name the package",
            readme_path.display()
        );

        let lib_rs = member.join("src/lib.rs");
        let lib = fs::read_to_string(&lib_rs).expect("read member lib.rs");
        assert!(
            lib.contains("#![doc = include_str!(\"../README.org\")]"),
            "{} must embed its README, so a stale one shows up in rustdoc",
            lib_rs.display()
        );
    }
}

/// Core packages must not depend on feature packages.
///
/// This is the direction that cannot be recovered from once it is allowed. A
/// core package that names a feature stops being reusable by the others, and
/// the compiler will happily accept it.
#[test]
fn core_packages_never_depend_on_a_feature() {
    for member in workspace_members() {
        if !member.starts_with("packages/core") {
            continue;
        }
        let manifest_path = member.join("Cargo.toml");
        let manifest = fs::read_to_string(&manifest_path).expect("read core manifest");
        assert!(
            !manifest.contains("paredit-feature-"),
            "{} depends on a feature package; core must not. \
             Move the shared type down into core, or the module up into the feature.",
            manifest_path.display()
        );
    }
}

/// Section 3.1: the dependency rule the layer directories used to express.
///
/// Layers are no longer directories, so "domain logic knows nothing about CLI
/// delivery" needs a mechanical statement. This is it: `clap` may appear only
/// under a `cli` path.
#[test]
fn domain_logic_never_depends_on_the_cli_argument_parser() {
    let mut offenders = Vec::new();
    for member in workspace_members() {
        for source in rust_sources(&member.join("src")) {
            let text = source.to_string_lossy();
            let in_cli = text.contains("/cli/")
                || text.ends_with("/cli.rs")
                // core/cli is the one package whose whole purpose is CLI
                // vocabulary; it is named for it.
                || text.contains("packages/core/cli/");
            if in_cli {
                continue;
            }
            let body = fs::read_to_string(&source).expect("read source");
            if body.lines().any(|line| {
                let code = line.split("//").next().unwrap_or_default();
                code.contains("use clap") || code.contains("clap::")
            }) {
                offenders.push(source);
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "clap must appear only under a cli path; found it in {offenders:?}"
    );
}

/// Section 9.3: `[lints]` is per-package and is NOT inherited.
///
/// A member that omits `[lints] workspace = true` loses
/// `unsafe_code = "deny"` with no error of any kind, which is why this is
/// checked mechanically rather than left to review.
#[test]
fn every_workspace_member_declares_the_shared_lints() {
    for member in workspace_members() {
        let manifest_path = member.join("Cargo.toml");
        let manifest = fs::read_to_string(&manifest_path).expect("read member manifest");
        assert!(
            manifest.contains("[lints]") && manifest.contains("workspace = true"),
            "{} must declare `[lints] workspace = true`, or it silently opts out of \
             unsafe_code = \"deny\"",
            manifest_path.display()
        );
    }
}

/// Modules that genuinely belong in the root, by the stated criterion.
///
/// Section 11.5.1: a module that *enumerates or aggregates several features*
/// can live neither in core (which may not name a feature) nor in any one
/// feature (which would have to name its siblings). `REGISTRY` naming all 170
/// lint rules is the canonical case: every rule depends on the engine, so a
/// registry inside the engine would be a cycle.
const COMPOSITION_ROOT: &[&str] = &[
    // Enumerates every lint rule; see section 4.2.
    "lint",
    // Runs the registry, so it cannot be core or a feature.
    "lint_report",
    // A development harness measured against the semantics layer, reached
    // by examples/semantic_coverage.rs through the public API.
    "semantic_coverage",
];

/// Modules parked in the root that do **not** meet the criterion above.
///
/// **Empty, and that is the point.** It held seven entries described as
/// "reports that still await a home". None of them was ever composition root:
/// each turned out to already *import* the package it belonged in, so the
/// homes were decided by existing coupling rather than by taste.
///
/// | module | home | what it already depended on |
/// | --- | --- | --- |
/// | `duplicate_export_report` | `feature/package` | sat beside `unused_export_report`, same `defpackage :export` |
/// | `duplicate_method_report` | `feature/lisp-analysis` | beside `method_combination_report`, `generic_dispatch_report` |
/// | `duplicate_slot_report` | `feature/lisp-analysis` | beside `class_hierarchy_report` |
/// | `shadowed_binding_report` | `feature/binding` | imported that package's `let_report` |
/// | `unused_parameter_report` | `feature/function-parameter` | imported its lambda-list parser |
/// | `symbol_report` | `feature/project-inventory` | beside `symbol_index_report` |
/// | `mutation_safety` | deleted | the file was empty |
///
/// No new package was needed for any of them.
///
/// Keep this list empty. An entry means a module was parked in the root rather
/// than given a home, and the fastest way to find that home is to read its
/// imports — the answer has been there each time.
const AWAITING_EXTRACTION: &[&str] = &[];

/// Section 3.1.1: the root crate holds the composition root and nothing else.
///
/// This used to walk `src/domain` and `src/application/usecase` and allow
/// anything on a list. Both directories are gone — they held 415 lines of
/// `pub use` re-exporting other packages, 26 of which anything referenced —
/// so walking them would now pass by finding nothing, which is the worst kind
/// of green.
///
/// It walks `src/` instead, which cannot disappear, and names what may be
/// there. A new top-level module is a deliberate decision about the
/// composition root rather than a directory somebody dropped a file into.
#[test]
fn the_root_crate_holds_only_the_composition_root() {
    const ALSO_ALLOWED: &[&str] = &[
        // The crate's own entry points.
        "lib",
        "main", // The delivery layer: clap tree, dispatch, protocol servers.
        "presentation",
    ];

    let entries = fs::read_dir("src").expect("read src/");
    for entry in entries.flatten() {
        let path = entry.path();
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if ALSO_ALLOWED.contains(&stem.as_str())
            || COMPOSITION_ROOT.contains(&stem.as_str())
            || AWAITING_EXTRACTION.contains(&stem.as_str())
        {
            continue;
        }
        panic!(
            "src/ holds `{stem}`, which is not the composition root. Put it in the \
             package that owns the concept — read its imports, the answer has been \
             there every time — or add it to COMPOSITION_ROOT with a reason that \
             survives the criterion: does it aggregate several features?"
        );
    }

    assert!(
        !Path::new("src/domain").exists() && !Path::new("src/application").exists(),
        "src/domain and src/application are gone deliberately. They were re-export \
         facades, and a directory named `domain` is where \"just put it here for now\" \
         goes — seven report modules had accumulated in one."
    );
}

/// The backlog is empty and stays empty.
///
/// Pinned as a test rather than a comment, because a comment does not fail.
/// The seven modules this list used to hold are gone, and each was placed by
/// reading its imports — so a new entry here is not "we will get to it", it is
/// "nobody checked which package this already depends on".
#[test]
fn nothing_is_parked_in_the_root() {
    assert!(
        AWAITING_EXTRACTION.is_empty(),
        "AWAITING_EXTRACTION holds {AWAITING_EXTRACTION:?}. Read the module's imports: every one of the \
         seven that used to be here already depended on the package it belonged in. \
         Move it there, or justify it in COMPOSITION_ROOT by the stated criterion \
         (does it aggregate several features?)."
    );
}

/// Nothing in the backlog meets the composition-root criterion.
///
/// The two lists exist for different reasons and must not blur together: a
/// module belongs in [`COMPOSITION_ROOT`] because it *cannot* live anywhere
/// else, and in [`AWAITING_EXTRACTION`] because it simply has not moved yet.
#[test]
fn the_two_root_allowances_are_disjoint() {
    for stem in AWAITING_EXTRACTION {
        assert!(
            !COMPOSITION_ROOT.contains(stem),
            "`{stem}` is in both lists. If it aggregates several features it is \
             composition root; if it does not, it is a package waiting to be made."
        );
    }
}
