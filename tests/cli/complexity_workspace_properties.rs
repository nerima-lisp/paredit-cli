use paredit_core_semantics::definition_reference::{
    CallableReferenceIndex, QuotedReferenceIndex, ValueReferenceIndex, ValueReferenceTargets,
    WorkspaceReference, WorkspaceReferenceIndex, collect_package_form_spans,
    collect_symbol_references, measure_reference_index_visits,
};
use paredit_core_semantics::lexical_scope::collect_unshadowed_symbol_references_counted;
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{SymbolName, SyntaxTree};
use paredit_feature_remove_unused::definition_report::domain::{
    build_parsed_definition_file, collect_unused_definition_candidates,
};
use proptest::prelude::*;
use proptest::test_runner::Config as ProptestConfig;
use std::fs;
use std::path::PathBuf;

const fn linear_visit_oracle(counts: [usize; 3]) -> bool {
    counts[1] <= counts[0] * 4 + 4 && counts[2] <= counts[1] * 4 + 4
}

#[test]
fn quoted_reference_index_visits_nodes_linearly_and_rejects_repeated_builds() {
    let mut counts = [0; 3];
    let mut repeated_builds = [0; 3];
    for (case, definitions) in [50, 200, 800].into_iter().enumerate() {
        let source = (0..definitions)
            .map(|name| format!("(defun f{name} () '(f{name} f{name}))\n"))
            .collect::<String>();
        let tree = SyntaxTree::parse_with_dialect(&source, Dialect::CommonLisp).unwrap();
        let view = tree.root_view();
        let index = QuotedReferenceIndex::new(Dialect::CommonLisp, &view);
        counts[case] = index.visited_nodes();
        repeated_builds[case] = (0..definitions)
            .map(|_| QuotedReferenceIndex::new(Dialect::CommonLisp, &view).visited_nodes())
            .sum();
    }
    assert_eq!(counts, [351, 1401, 5601]);
    assert!(linear_visit_oracle(counts), "{counts:?}");
    assert!(!linear_visit_oracle(repeated_builds), "{repeated_builds:?}");
}

#[test]
fn value_reference_index_visits_sparse_definitions_linearly_and_rejects_full_scans() {
    let mut indexed_counts = [0; 3];
    let mut broken_counts = [0; 3];
    for (case, definitions) in [50, 200, 800].into_iter().enumerate() {
        let source = (0..definitions)
            .map(|name| format!("(defun f{name} () (g f{name}) 'f{name})\n"))
            .collect::<String>();
        let symbols: Vec<_> = (0..definitions)
            .map(|name| SymbolName::new(format!("f{name}")).unwrap())
            .collect();
        let tree = SyntaxTree::parse_with_dialect(&source, Dialect::CommonLisp).unwrap();
        let root = tree.root_view();
        let targets = ValueReferenceTargets::new(Dialect::CommonLisp, &symbols);
        let index = ValueReferenceIndex::new(&root, &source, &targets);
        indexed_counts[case] = index.visited_nodes();
        for symbol in &symbols {
            let mut expected = Vec::new();
            broken_counts[case] += collect_unshadowed_symbol_references_counted(
                Dialect::CommonLisp,
                &root,
                symbol,
                &source,
                &mut expected,
            );
            assert_eq!(index.spans(symbol), expected);
        }
    }
    assert!(indexed_counts[0] > 50);
    assert!(linear_visit_oracle(indexed_counts), "{indexed_counts:?}");
    assert!(!linear_visit_oracle(broken_counts), "{broken_counts:?}");
    eprintln!("value index visits: {indexed_counts:?}; full scans: {broken_counts:?}");
}

#[test]
fn repeated_definition_names_do_not_repeat_index_construction() {
    let mut counts = [0; 3];
    for (case, definitions) in [50, 200, 800].into_iter().enumerate() {
        let source = "(defun repeated () repeated)\n".repeat(definitions);
        let symbol = SymbolName::new("repeated".to_owned()).unwrap();
        let symbols = vec![symbol.clone(); definitions];
        let tree = SyntaxTree::parse_with_dialect(&source, Dialect::CommonLisp).unwrap();
        let targets = ValueReferenceTargets::new(Dialect::CommonLisp, &symbols);
        let index = ValueReferenceIndex::new(&tree.root_view(), &source, &targets);
        assert_eq!(index.spans(&symbol).len(), definitions);
        let file = build_parsed_definition_file(
            PathBuf::from("repeated.lisp"),
            Dialect::CommonLisp,
            &tree,
            &source,
        )
        .unwrap();
        let (reports, visits) = measure_reference_index_visits(|| {
            collect_unused_definition_candidates(&[file]).unwrap()
        });
        counts[case] = visits;
        let output_count: usize = reports[0]
            .definitions
            .iter()
            .map(|item| item.references.len())
            .sum();
        assert_eq!(output_count, definitions * (definitions - 1));
    }
    assert!(linear_visit_oracle(counts), "{counts:?}");
}

#[test]
fn unused_definitions_visit_sparse_multiple_files_linearly() {
    let mut indexed_counts = [0; 3];
    let mut broken_counts = [0; 3];
    for (case, count) in [50, 200, 800].into_iter().enumerate() {
        let mut files = Vec::with_capacity(count);
        let mut trees = Vec::with_capacity(count);
        let mut symbols = Vec::with_capacity(count);
        for index in 0..count {
            let text = format!("(defun f{index} () 0)\n");
            let tree = SyntaxTree::parse_with_dialect(&text, Dialect::CommonLisp).unwrap();
            files.push(
                build_parsed_definition_file(
                    PathBuf::from(format!("f{index}.lisp")),
                    Dialect::CommonLisp,
                    &tree,
                    &text,
                )
                .unwrap(),
            );
            trees.push(tree.root_view());
            symbols.push(SymbolName::new(format!("f{index}")).unwrap());
        }
        let (reports, visits) = measure_reference_index_visits(|| {
            collect_unused_definition_candidates(&files).unwrap()
        });
        indexed_counts[case] = visits;
        assert!(reports.iter().all(|report| {
            report
                .definitions
                .iter()
                .all(|item| item.references.is_empty())
        }));
        for symbol in &symbols {
            for (root, file) in trees.iter().zip(&files) {
                let mut ignored = Vec::new();
                broken_counts[case] += collect_unshadowed_symbol_references_counted(
                    file.dialect,
                    root,
                    symbol,
                    &file.text,
                    &mut ignored,
                );
            }
        }
    }
    assert!(indexed_counts[0] > 50);
    assert!(linear_visit_oracle(indexed_counts), "{indexed_counts:?}");
    assert!(!linear_visit_oracle(broken_counts), "{broken_counts:?}");
    eprintln!("unused definition index visits: {indexed_counts:?}; full scans: {broken_counts:?}");
}

#[test]
fn workspace_postings_preserve_file_order_dialect_matching_and_package_exclusion() {
    let inputs = [
        (
            Dialect::CommonLisp,
            "(defpackage :foo (:export :foo))\n(foo) #'foo 'foo",
        ),
        (Dialect::Scheme, "(let ((foo 1)) foo) foo Foo 'foo"),
        (
            Dialect::CommonLisp,
            "(flet ((foo () #'foo)) #'foo) (pkg:foo)",
        ),
        (Dialect::Clojure, "(foo Foo) `(foo ~Foo)"),
    ];
    let symbols: Vec<_> = ["foo", "Foo", "pkg:foo", "missing"]
        .into_iter()
        .map(|name| SymbolName::new(name.to_owned()).unwrap())
        .collect();
    let mut workspace = WorkspaceReferenceIndex::default();
    let mut expected = vec![Vec::new(); symbols.len()];
    for (file_index, (dialect, source)) in inputs.into_iter().enumerate() {
        let tree = SyntaxTree::parse_with_dialect(source, dialect).unwrap();
        let root = tree.root_view();
        let mut packages = Vec::new();
        collect_package_form_spans(dialect, &root, &mut packages);
        let targets = ValueReferenceTargets::new(dialect, &symbols);
        let values = ValueReferenceIndex::new(&root, source, &targets);
        let callable = CallableReferenceIndex::new(dialect, &root);
        let quoted = QuotedReferenceIndex::new(dialect, &root);
        workspace.add_file(file_index, &values, &callable, &quoted, &packages);
        for (index, symbol) in symbols.iter().enumerate() {
            let mut spans = Vec::new();
            collect_symbol_references(dialect, &root, symbol, source, &mut spans);
            expected[index].extend(
                spans
                    .into_iter()
                    .filter(|span| !packages.iter().any(|package| package.contains_span(*span)))
                    .map(|span| WorkspaceReference { file_index, span }),
            );
        }
    }
    for (symbol, expected) in symbols.iter().zip(expected) {
        assert_eq!(
            workspace.references(symbol).collect::<Vec<_>>(),
            expected,
            "{}",
            symbol.as_str()
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn reference_indexes_preserve_individual_reference_results(
        forms in proptest::collection::vec(0usize..6, 1..20)
    ) {
        let fragments = [
            "(let ((foo bar)) (foo bar))",
            "'(foo bar)",
            "`(foo ,bar)",
            "(flet ((foo () #'bar)) #'foo #'bar)",
            "(function (setf foo))",
            "(lambda (bar) (foo bar))",
        ];
        let source = forms.iter().map(|&index| fragments[index]).collect::<Vec<_>>().join("\n");
        for dialect in [Dialect::CommonLisp, Dialect::EmacsLisp, Dialect::Scheme, Dialect::Clojure] {
            let tree = SyntaxTree::parse_with_dialect(&source, dialect).unwrap();
            let view = tree.root_view();
            let quoted = QuotedReferenceIndex::new(dialect, &view);
            let callable = CallableReferenceIndex::new(dialect, &view);
            let symbols: Vec<_> = ["foo", "bar", "FOO", "missing"].into_iter()
                .map(|name| SymbolName::new(name.to_owned()).unwrap()).collect();
            let targets = ValueReferenceTargets::new(dialect, &symbols);
            let values = ValueReferenceIndex::new(&view, &source, &targets);
            for symbol in &symbols {
                let mut expected = Vec::new();
                collect_symbol_references(dialect, &view, symbol, &source, &mut expected);
                let mut actual = values.spans(symbol).to_vec();
                actual.extend_from_slice(callable.spans(symbol));
                actual.extend_from_slice(quoted.spans(symbol));
                prop_assert_eq!(actual, expected, "{:?}: {}: {}", dialect, source, symbol.as_str());
            }
        }
    }
}

#[test]
fn warm_lint_cache_hit_does_not_parse_the_source() {
    use super::fresh_temp_dir;
    use paredit_core_safety::cache::AnalysisCache;
    use paredit_core_safety::hash::stable_text_hash;

    let directory = fresh_temp_dir("complexity-warm-cache");
    let cache_dir = directory.join("cache");
    let source_path = directory.join("source.lisp");
    let valid_source = "(defun f () nil)\n";
    fs::write(&source_path, valid_source).expect("write valid source");

    let command = |source_path: &std::path::Path, cache_dir: &std::path::Path| {
        let mut command = assert_cmd::Command::cargo_bin("paredit").expect("binary");
        command
            .args(["inspect", "lint"])
            .arg(source_path)
            .arg("--cache-dir")
            .arg(cache_dir)
            .args(["--rule", "empty-let", "--output", "json"]);
        command
    };

    let cold = command(&source_path, &cache_dir)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let cache = AnalysisCache::open(&cache_dir, env!("CARGO_PKG_VERSION"))
        .expect("open the cache the cold run created");
    let discriminator = format!("rules=empty-let|settings=|custom={}", stable_text_hash(""));
    let discriminator = format!("{discriminator}|dialect=CommonLisp");
    let valid_key = cache.key("lint", &discriminator, valid_source);
    assert!(
        cache.get(&valid_key).is_some(),
        "the reconstructed discriminator must address the entry the cold run wrote"
    );

    let warm = command(&source_path, &cache_dir)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(warm, cold, "the cache hit must report the cold result");

    let invalid_source = "(defun f ()";
    let invalid_key = cache.key("lint", &discriminator, invalid_source);
    assert!(
        cache.put(&invalid_key, &serde_json::json!({ "findings": [] })),
        "write a signed entry for the unparseable source"
    );
    fs::write(&source_path, invalid_source).expect("replace source with unparseable text");

    command(&source_path, &cache_dir).assert().success();
}
