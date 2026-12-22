use std::fs;
use std::path::PathBuf;
use syn::visit::{self, Visit};

use super::{fresh_temp_dir, paredit};

fn support_files() -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir("packages/feature")
        .expect("feature directory")
        .map(|entry| entry.expect("feature entry").path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("lint-"))
        })
        .map(|path| path.join("src/support.rs"))
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    assert_eq!(files.len(), 40);
    files
}

const SHARED_DEFINITIONS: &[&str] = &[
    "QuoteState",
    "OperatorScope",
    "walk_evaluated",
    "walk_positioned",
    "walk_evaluated_forms",
    "path_child_containing",
    "is_unevaluated_in_with_head",
    "enclosing_quote_state_at",
    "root_child_index_containing",
    "root_child_index_after_start",
    "for_each_evaluated_positioned",
    "for_each_evaluated_branch_positioned",
    "for_each_subview_with_outer_quote_state",
    "for_each_evaluated_clojure_subview",
    "is_clojure_unevaluated_at",
];

const DEFINITION_EXCEPTIONS: &[(&str, &str)] = &[
    (
        "packages/core/syntax/src/selector/rewrite.rs",
        "syntax cannot depend on lint-engine and protects rewrites",
    ),
    (
        "packages/feature/lint-convention/src/ignore_declaration_conflict.rs",
        "signed quasi depth identifies the enclosing lexical scope",
    ),
];

fn quote_shaped(item: &syn::ItemStruct, source: &str) -> bool {
    let mut boolean = false;
    let mut integer = false;
    for field in &item.fields {
        if let syn::Type::Path(path) = &field.ty {
            if let Some(last) = path.path.segments.last() {
                let ty = last.ident.to_string();
                boolean |= ty == "bool";
                integer |= [
                    "u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize",
                ]
                .contains(&ty.as_str());
            }
        }
    }
    boolean
        && integer
        && source.contains(&format!("impl {}", item.ident))
        && source.contains("ReaderPrefix::Quasiquote")
        && source.contains("ReaderPrefix::Unquote")
}

#[derive(Default)]
struct DefinitionScan<'a> {
    source: &'a str,
    found: Vec<String>,
}

impl<'ast> Visit<'ast> for DefinitionScan<'_> {
    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        let name = item.ident.to_string();
        if SHARED_DEFINITIONS.contains(&name.as_str()) || quote_shaped(item, self.source) {
            self.found.push(name);
        }
        visit::visit_item_struct(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        let name = item.ident.to_string();
        if SHARED_DEFINITIONS.contains(&name.as_str()) {
            self.found.push(name);
        }
        visit::visit_item_enum(self, item);
    }

    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        let name = item.ident.to_string();
        if SHARED_DEFINITIONS.contains(&name.as_str()) {
            self.found.push(name);
        }
        visit::visit_item_type(self, item);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        let name = item.sig.ident.to_string();
        if SHARED_DEFINITIONS.contains(&name.as_str()) {
            self.found.push(name);
        }
        visit::visit_item_fn(self, item);
    }
}

fn scan_definitions(source: &str) -> Vec<String> {
    let syntax = syn::parse_file(source).expect("parse Rust source");
    let mut scan = DefinitionScan {
        source,
        found: Vec::new(),
    };
    scan.visit_file(&syntax);
    scan.found
}

#[test]
fn shared_definitions_are_confined_to_engine_and_documented_exceptions() {
    let mut pending = vec![PathBuf::from("packages")];
    let mut exceptions_seen = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).expect("read package directory") {
            let entry = entry.expect("read package entry");
            let kind = entry.file_type().expect("package entry type");
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file()
                && path.extension().is_some_and(|ext| ext == "rs")
                && !path.starts_with("packages/core/lint-engine")
            {
                let source = fs::read_to_string(&path).expect("read Rust source");
                let found = scan_definitions(&source);
                if !found.is_empty() {
                    let entry = DEFINITION_EXCEPTIONS
                        .iter()
                        .find(|(allowed, _)| path == std::path::Path::new(allowed));
                    let (_, reason) = entry.unwrap_or_else(|| {
                        panic!(
                            "{}: unexpected shared definitions {found:?}",
                            path.display()
                        )
                    });
                    assert!(!reason.is_empty());
                    assert_eq!(found, ["QuoteState"]);
                    exceptions_seen.push(path);
                }
            }
        }
    }
    exceptions_seen.sort();
    let mut expected: Vec<_> = DEFINITION_EXCEPTIONS
        .iter()
        .map(|(path, _)| PathBuf::from(path))
        .collect();
    expected.sort();
    assert_eq!(exceptions_seen, expected);
}

#[test]
fn shared_definition_scan_detects_a_renamed_quote_state() {
    let source = r#"
        struct Renamed { hard: bool, depth: u32 }
        impl Renamed { fn step(&mut self, prefix: ReaderPrefix) {
            match prefix { ReaderPrefix::Quasiquote => self.depth += 1,
                ReaderPrefix::Unquote => self.depth -= 1, _ => {} }
        } }
    "#;
    assert_eq!(scan_definitions(source), ["Renamed"]);
    assert!(scan_definitions("struct Other { active: bool, count: u32 }").is_empty());
}

#[test]
fn support_code_size_and_shared_definition_contract() {
    const NON_TEST_CODE_LIMIT: usize = 7550;
    let mut all_lines = 0;
    let mut production_code = 0;
    let forbidden = [
        "QuoteState",
        "OperatorScope",
        "walk_evaluated",
        "walk_positioned",
        "walk_evaluated_forms",
        "path_child_containing",
        "is_unevaluated_in_with_head",
        "enclosing_quote_state_at",
    ];
    for path in support_files() {
        let source = fs::read_to_string(&path).expect("read support source");
        let mut tests = false;
        let mut previous = "";
        for line in source.lines() {
            all_lines += 1;
            if line == "mod tests {" && previous == "#[cfg(test)]" {
                tests = true;
            }
            let trimmed = line.trim();
            if !tests && !trimmed.is_empty() && !trimmed.starts_with("//") {
                production_code += 1;
            }
            if !trimmed.starts_with("//") {
                let words: Vec<_> = trimmed
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .filter(|word| !word.is_empty())
                    .collect();
                for pair in words.windows(2) {
                    assert!(
                        !["struct", "enum", "type", "fn"].contains(&pair[0])
                            || !forbidden.contains(&pair[1]),
                        "{} redefines {}",
                        path.display(),
                        pair[1]
                    );
                }
            }
            previous = line;
        }
    }
    eprintln!(
        "support lines: {all_lines}; difference from 9000: {:+}; non-test code: {production_code}/{NON_TEST_CODE_LIMIT}",
        all_lines as isize - 9000
    );
    assert!(production_code <= NON_TEST_CODE_LIMIT);
}

#[test]
fn standalone_lint_returns_the_first_failure_in_input_order() {
    let dir = fresh_temp_dir("lint-ordered-failures");
    let good: Vec<_> = (0..8)
        .map(|index| {
            let path = dir.join(format!("good-{index}.lisp"));
            fs::write(&path, "(print 1)\n").expect("write good input");
            path
        })
        .collect();
    let broken = dir.join("broken.lisp");
    let missing = dir.join("missing.lisp");
    fs::write(&broken, "(defun broken (\n").expect("write broken input");
    let run = |paths: &[&PathBuf]| {
        let mut command = paredit();
        command.args(["inspect", "leftover-print-debug", "--output", "json"]);
        for path in paths {
            command.arg(path);
        }
        command.output().expect("run standalone lint")
    };
    let broken_only = run(&[&broken]);
    let missing_only = run(&[&missing]);
    assert!(!broken_only.status.success());
    assert!(!missing_only.status.success());
    let mut mixed: Vec<_> = good.iter().collect();
    mixed.insert(2, &broken);
    mixed.insert(5, &missing);
    let first_broken = run(&mixed);
    assert_eq!(first_broken.status.code(), broken_only.status.code());
    assert_eq!(first_broken.stdout, broken_only.stdout);
    assert_eq!(first_broken.stderr, broken_only.stderr);
    mixed.swap(2, 5);
    let first_missing = run(&mixed);
    assert_eq!(first_missing.status.code(), missing_only.status.code());
    assert_eq!(first_missing.stdout, missing_only.stdout);
    assert_eq!(first_missing.stderr, missing_only.stderr);
}

proptest::proptest! {
    #[test]
    fn longhand_quasiquote_is_data_in_thirty_crate_connections(n in 0u16..1000) {
        use paredit_core_syntax::sexpr::{ByteSpan, ExpressionView, SyntaxTree};
        use paredit_core_syntax::view_query::list_head;

        fn find<'a>(node: &'a ExpressionView, head: &str) -> Option<&'a ExpressionView> {
            if list_head(node) == Some(head) {
                return Some(node);
            }
            node.children.iter().find_map(|child| find(child, head))
        }

        let source = format!("(quasiquote ((probe {n}) (unquote (escaped {n}))))");
        let tree = SyntaxTree::parse(&source).expect("parse generated form");
        let root = tree.root_view();
        let probe = find(&root, "probe").expect("probe");
        let escaped = find(&root, "escaped").expect("escaped");
        type QuoteCheck = fn(&SyntaxTree, ByteSpan) -> bool;
        let checks: &[(&str, QuoteCheck)] = &[
            ("build-system", paredit_feature_lint_build_system::support::is_unevaluated_at),
            ("conditional", paredit_feature_lint_conditional::support::is_unevaluated_at),
            ("contract-annotation", paredit_feature_lint_contract_annotation::support::is_unevaluated_at),
            ("condition-system", paredit_feature_lint_condition_system::support::is_unevaluated_at),
            ("condition-depth", paredit_feature_lint_condition_depth::support::is_unevaluated_at),
            ("clojure-depth", paredit_feature_lint_clojure_depth::support::is_unevaluated_at),
            ("clojure-idiom", paredit_feature_lint_clojure_idiom::support::is_unevaluated_at),
            ("concurrency", paredit_feature_lint_concurrency::support::is_unevaluated_at),
            ("documentation", paredit_feature_lint_documentation::support::is_unevaluated_at),
            ("destructive-sequence", paredit_feature_lint_destructive_sequence::support::is_unevaluated_at),
            ("introspection", paredit_feature_lint_introspection::support::is_unevaluated_at),
            ("package-hygiene", paredit_feature_lint_package_hygiene::support::is_unevaluated_at),
            ("pathname-io", paredit_feature_lint_pathname_io::support::is_unevaluated_at),
            ("control-flow", paredit_feature_lint_control_flow::support::is_unevaluated_at),
            ("call-shape", paredit_feature_lint_call_shape::support::is_unevaluated_at),
            ("macro-authoring", paredit_feature_lint_macro_authoring::support::is_unevaluated_at),
            ("numeric", paredit_feature_lint_numeric::support::is_unevaluated_at),
            ("safety", paredit_feature_lint_safety::support::is_unevaluated_at),
            ("sequence", paredit_feature_lint_sequence::support::is_unevaluated_at),
            ("testing", paredit_feature_lint_testing::support::is_unevaluated_at),
            ("portability", paredit_feature_lint_portability::support::is_unevaluated_at),
            ("string-char", paredit_feature_lint_string_char::support::is_unevaluated_at),
            ("type-declaration", paredit_feature_lint_type_declaration::support::is_unevaluated_at),
            ("fennel-janet-depth", paredit_feature_lint_fennel_janet_depth::support::is_unevaluated_at),
            ("fennel-janet-idiom", paredit_feature_lint_fennel_janet_idiom::support::is_unevaluated_at),
            ("hy-depth", paredit_feature_lint_hy_depth::support::is_unevaluated_at),
            ("scheme-idiom", paredit_feature_lint_scheme_idiom::support::is_unevaluated_at),
        ];
        for (name, check) in checks {
            proptest::prop_assert!(check(&tree, probe.span), "{}: template data", name);
            proptest::prop_assert!(!check(&tree, escaped.span), "{}: unquote", name);
        }
        proptest::prop_assert!(paredit_feature_lint_generic_dispatch::support::is_unevaluated_at(&tree, probe));
        proptest::prop_assert!(!paredit_feature_lint_generic_dispatch::support::is_unevaluated_at(&tree, escaped));
        proptest::prop_assert!(paredit_feature_lint_form_shape::support::quote_state_at(&tree, probe.span).is_data());
        proptest::prop_assert!(!paredit_feature_lint_form_shape::support::quote_state_at(&tree, escaped.span).is_data());
        let mut visited = Vec::new();
        paredit_feature_lint_iteration_flow::support::for_each_evaluated_subview(&root, |view| {
            if let Some(head) = list_head(view) { visited.push(head.to_owned()); }
        });
        proptest::prop_assert!(!visited.iter().any(|head| head == "probe"));
        proptest::prop_assert!(visited.iter().any(|head| head == "escaped"));
    }
}
