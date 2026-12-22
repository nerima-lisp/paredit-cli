use paredit_core_semantics::semantics::binding::{BindingId, build_binding_table};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{Path, SymbolName, SyntaxTree};
use paredit_feature_rename::rename::domain::{
    RenameBindingRequest, RenameTarget, plan_rename_binding,
};
use proptest::prelude::*;

const DIALECTS: [Dialect; 10] = [
    Dialect::CommonLisp,
    Dialect::EmacsLisp,
    Dialect::Lfe,
    Dialect::Scheme,
    Dialect::Racket,
    Dialect::Clojure,
    Dialect::Hy,
    Dialect::Carp,
    Dialect::Janet,
    Dialect::Fennel,
];

#[derive(Debug, PartialEq, Eq)]
struct Graph {
    definitions: usize,
    references: Vec<Option<usize>>,
}

fn graph(input: &str, dialect: Dialect) -> Graph {
    let tree = SyntaxTree::parse_with_dialect(input, dialect).expect("parse graph input");
    let table = build_binding_table(dialect, &tree.root_view(), input);
    let bindings: Vec<(BindingId, _)> = table.bindings().collect();
    let mut references = Vec::new();
    for (id, binding) in &bindings {
        for span in binding.references() {
            references.push((
                span.start(),
                bindings.iter().position(|(candidate, _)| candidate == id),
            ));
        }
    }
    references.sort_by_key(|(position, _)| *position);
    Graph {
        definitions: bindings.len(),
        references: references.into_iter().map(|(_, target)| target).collect(),
    }
}

#[derive(Clone, Copy)]
enum BrokenRename {
    MissingReferences,
    CapturedByInnerBinding,
}

fn broken_rename(input: &str, dialect: Dialect, broken: BrokenRename) -> String {
    let tree = SyntaxTree::parse_with_dialect(input, dialect).expect("parse fixture");
    let table = build_binding_table(dialect, &tree.root_view(), input);
    let bindings: Vec<_> = table.bindings().collect();
    let outer = bindings.first().expect("outer binding").1;
    let mut edits = vec![outer.definition()];
    if let BrokenRename::CapturedByInnerBinding = broken {
        edits.push(bindings.last().expect("inner binding").1.definition());
        edits.extend_from_slice(outer.references());
    }
    edits.sort_by_key(|span| std::cmp::Reverse(span.start()));
    let mut output = input.to_owned();
    for span in edits {
        output.replace_range(span.start().get()..span.end().get(), "renamed");
    }
    output
}

fn fixture(dialect: Dialect, outer: &str, inner: &str) -> String {
    match dialect {
        Dialect::CommonLisp
        | Dialect::EmacsLisp
        | Dialect::Lfe
        | Dialect::Scheme
        | Dialect::Racket => format!("(lambda ({outer}) (lambda ({inner}) {outer}))"),
        _ => format!("(fn [{outer}] (fn [{inner}] {outer}))"),
    }
}

#[test]
fn binding_rename_handles_unknown_call_scope() {
    let input = "(let [x 1] (unknown x))";
    let result = plan_rename_binding(RenameBindingRequest {
        input,
        dialect: Dialect::Clojure,
        target: RenameTarget::Path(Path::from_indexes(vec![0])),
        from: SymbolName::new("x").unwrap(),
        to: SymbolName::new("renamed").unwrap(),
    });
    assert_eq!(
        result.unwrap().rewritten,
        "(let [renamed 1] (unknown renamed))"
    );
}

#[test]
fn hy_and_carp_let_rename_preserves_quoted_names() {
    for dialect in [Dialect::Hy, Dialect::Carp] {
        let plan = plan_rename_binding(RenameBindingRequest {
            input: "(let [x 1] (list x 'x))",
            dialect,
            target: RenameTarget::Path(Path::from_indexes(vec![0])),
            from: SymbolName::new("x").unwrap(),
            to: SymbolName::new("y").unwrap(),
        })
        .unwrap_or_else(|error| panic!("{dialect:?}: {error}"));
        assert_eq!(plan.rewritten, "(let [y 1] (list y 'x))", "{dialect:?}");
    }
}

#[test]
fn case_keys_and_qualified_references_are_protected() {
    let plan = |input| {
        plan_rename_binding(RenameBindingRequest {
            input,
            dialect: Dialect::CommonLisp,
            target: RenameTarget::Path(Path::from_indexes(vec![0])),
            from: SymbolName::new("x").unwrap(),
            to: SymbolName::new("y").unwrap(),
        })
    };
    let result = plan("(let ((x 1)) (case x ((a x) x)))").unwrap();
    assert_eq!(result.rewritten, "(let ((y 1)) (case y ((a x) y)))");
    assert!(plan("(let ((x 1)) (list x pkg:x))").is_err());
}

#[test]
fn common_lisp_function_head_does_not_capture_value_binding() {
    let input = "(let ((x 1)) (foo y) x)";
    let plan = plan_rename_binding(RenameBindingRequest {
        input,
        dialect: Dialect::CommonLisp,
        target: RenameTarget::Path(Path::from_indexes(vec![0])),
        from: SymbolName::new("x").unwrap(),
        to: SymbolName::new("foo").unwrap(),
    })
    .unwrap();
    assert_eq!(plan.rewritten, "(let ((foo 1)) (foo y) foo)");
}

#[test]
fn a_binding_initializer_does_not_see_that_binding() {
    let plan = plan_rename_binding(RenameBindingRequest {
        input: "(let ((x y)) x)",
        dialect: Dialect::CommonLisp,
        target: RenameTarget::Path(Path::from_indexes(vec![0])),
        from: SymbolName::new("x").unwrap(),
        to: SymbolName::new("y").unwrap(),
    })
    .unwrap();
    assert_eq!(plan.rewritten, "(let ((y y)) y)");
}

#[test]
fn local_case_function_keeps_evaluated_arguments() {
    let plan = plan_rename_binding(RenameBindingRequest {
        input: "(flet ((case (a b) a)) (let ((x 1)) (case nil ((lambda () x)))))",
        dialect: Dialect::CommonLisp,
        target: RenameTarget::Path(Path::from_indexes(vec![0, 2])),
        from: SymbolName::new("x").unwrap(),
        to: SymbolName::new("y").unwrap(),
    })
    .unwrap();
    assert_eq!(
        plan.rewritten,
        "(flet ((case (a b) a)) (let ((y 1)) (case nil ((lambda () y)))))"
    );
}

#[test]
fn loop_rename_rejects_capture_and_local_loop_remains_a_call() {
    let request = |input, path| RenameBindingRequest {
        input,
        dialect: Dialect::CommonLisp,
        target: RenameTarget::Path(Path::from_indexes(path)),
        from: SymbolName::new("x").unwrap(),
        to: SymbolName::new("y").unwrap(),
    };
    assert!(
        plan_rename_binding(request(
            "(let ((x 1)) (loop repeat 1 do (print y x)))",
            vec![0]
        ))
        .is_err()
    );
    let plan = plan_rename_binding(request(
        "(flet ((loop (a b) a)) (let ((x 1)) (loop for x)))",
        vec![0, 2],
    ))
    .unwrap();
    assert_eq!(
        plan.rewritten,
        "(flet ((loop (a b) a)) (let ((y 1)) (loop for y)))"
    );
}

#[test]
fn escaped_colon_is_not_a_package_qualifier() {
    let plan = plan_rename_binding(RenameBindingRequest {
        input: "(let ((|x:y| 1)) |x:y|)",
        dialect: Dialect::CommonLisp,
        target: RenameTarget::Path(Path::from_indexes(vec![0])),
        from: SymbolName::new("|x:y|").unwrap(),
        to: SymbolName::new("z").unwrap(),
    })
    .unwrap();
    assert_eq!(plan.rewritten, "(let ((z 1)) z)");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn rename_preserves_reference_definition_graph(name in prop::sample::select(vec!["alpha", "bravo", "charlie"])) {
        let mut reached = 0;
        for dialect in DIALECTS {
            let input = fixture(dialect, name, "other");
            let before = graph(&input, dialect);
            prop_assert_eq!(&before, &Graph { definitions: 2, references: vec![Some(0)] }, "{:?}", dialect);
            let plan = plan_rename_binding(RenameBindingRequest {
                input: &input,
                dialect,
                target: RenameTarget::Path(Path::from_indexes(vec![0])),
                from: SymbolName::new(name).unwrap(),
                to: SymbolName::new("renamed").unwrap(),
            }).unwrap_or_else(|error| panic!("{dialect:?}: {error}"));
            prop_assert!(plan.changed, "{dialect:?}");
            prop_assert_eq!(&before, &graph(&plan.rewritten, dialect), "{:?}", dialect);
            prop_assert_ne!(&before, &graph(&broken_rename(&input, dialect, BrokenRename::CapturedByInnerBinding), dialect), "{:?}", dialect);
            prop_assert_ne!(&before, &graph(&broken_rename(&input, dialect, BrokenRename::MissingReferences), dialect), "{:?}", dialect);
            reached += 1;
        }
        prop_assert_eq!(reached, DIALECTS.len());
    }
}
