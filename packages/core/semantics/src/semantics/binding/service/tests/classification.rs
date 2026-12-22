use crate::semantics::NodeKey;
use crate::semantics::binding::{ReferenceClassification, ReferenceNamespace};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{ByteOffset, ByteSpan};

use super::{build, build_in};

fn key(input: &str, text: &str, index: usize) -> NodeKey {
    let start = input.match_indices(text).nth(index).expect("occurrence").0;
    NodeKey::atom(ByteSpan::new(
        ByteOffset::new(start),
        ByteOffset::new(start + text.len()),
    ))
}

#[test]
fn classifies_resolved_free_and_quoted_atoms() {
    let input = "(let ((x 1)) (list x y 'x))";
    let table = build(input);
    let resolved = table.resolve(key(input, "x", 1)).expect("resolved x");
    assert_eq!(
        table.classify(key(input, "x", 1)),
        ReferenceClassification::Resolved {
            binding: resolved,
            namespace: ReferenceNamespace::Value,
        }
    );
    assert_eq!(
        table.classify(key(input, "y", 0)),
        ReferenceClassification::Free {
            namespace: ReferenceNamespace::Value,
        }
    );
    assert_eq!(
        table.classify(key(input, "x", 2)),
        ReferenceClassification::NonEvaluated
    );
}

#[test]
fn unknown_call_classifies_arguments_and_quoted_data() {
    let input = "(let ((x 1)) (unknown x 'x))";
    let table = build(input);
    let binding = table.resolve(key(input, "x", 1)).expect("resolved x");
    assert!(
        matches!(table.classify(key(input, "x", 1)), ReferenceClassification::Resolved { binding: id, .. } if id == binding)
    );
    assert_eq!(
        table.classify(key(input, "x", 2)),
        ReferenceClassification::NonEvaluated
    );
}

#[test]
fn clojure_metadata_is_not_a_binding_and_deref_resolves() {
    let input = "(let [^String a 1] @a)";
    let table = build_in(Dialect::Clojure, input);
    let reference = key(input, "a", 1);
    let binding = table.resolve(reference).expect("deref resolves");
    assert_eq!(table.bindings().count(), 1);
    assert_eq!(
        table.classify(reference),
        ReferenceClassification::Resolved {
            binding,
            namespace: ReferenceNamespace::Unified,
        }
    );
}

#[test]
fn clojure_shadowing_restores_the_outer_binding() {
    let input = "(let [x 1] (let [x 2] x) x)";
    let table = build_in(Dialect::Clojure, input);
    let inner = table.resolve(key(input, "x", 2)).expect("inner x");
    let outer = table.resolve(key(input, "x", 3)).expect("outer x");
    assert_ne!(inner, outer);
    assert_eq!(table.binding(inner).definition(), key_span(input, "x", 1));
    assert_eq!(table.binding(outer).definition(), key_span(input, "x", 0));
}

#[test]
fn hy_and_carp_let_bindings_resolve_and_preserve_quotes() {
    for (dialect, input) in [
        (Dialect::Hy, "(let [x 1] (list x 'x))"),
        (Dialect::Carp, "(let [x 1] (list x 'x))"),
    ] {
        let table = build_in(dialect, input);
        let binding = table
            .resolve(key(input, "x", 1))
            .expect("resolved reference");
        assert_eq!(table.binding(binding).definition(), key_span(input, "x", 0));
        assert_eq!(
            table.classify(key(input, "x", 2)),
            ReferenceClassification::NonEvaluated
        );
    }
}

fn key_span(input: &str, text: &str, index: usize) -> ByteSpan {
    let start = input.match_indices(text).nth(index).expect("occurrence").0;
    ByteSpan::new(ByteOffset::new(start), ByteOffset::new(start + text.len()))
}

#[test]
fn loop_iteration_scope_keeps_initializers_outside_and_restores_outer_binding() {
    for keyword in ["for", "as"] {
        for preposition in ["in", "on", "across"] {
            let input = format!("(let ((x 1)) (loop {keyword} x {preposition} x collect x) x)");
            let table = build(&input);
            let initial = table.resolve(key(&input, "x", 2)).expect("initializer");
            let body = table.resolve(key(&input, "x", 3)).expect("body");
            let after = table.resolve(key(&input, "x", 4)).expect("after loop");
            assert_ne!(initial, body);
            assert_eq!(initial, after);
            assert_eq!(table.binding(body).definition(), key_span(&input, "x", 1));
        }
    }
}

#[test]
fn loop_with_registers_binding_and_local_loop_function_does_not() {
    let input = "(loop with x = 1 collect x)";
    let table = build(input);
    let body = table.resolve(key(input, "x", 1)).expect("loop binding");
    assert_eq!(table.binding(body).definition(), key_span(input, "x", 0));

    let input = "(flet ((loop (a b c d) d)) (loop for x in x))";
    let table = build(input);
    assert!(
        table
            .bindings()
            .all(|(_, binding)| binding.name().as_str() != "x")
    );
}

#[test]
fn common_lisp_loop_destructuring_binds_underscore() {
    let input = "(let ((x 1)) (loop for (_ x) in xs collect (list _ x)) x)";
    let table = build(input);
    let underscore = table.resolve(key(input, "_", 1)).expect("loop underscore");
    assert_eq!(
        table.binding(underscore).definition(),
        key_span(input, "_", 0)
    );
    let inside = table.resolve(key(input, "x", 3)).expect("inner x");
    let outside = table.resolve(key(input, "x", 4)).expect("outer x");
    assert_ne!(inside, outside);
}

#[test]
fn common_lisp_loop_rejects_numeric_or_constant_binding_patterns() {
    for pattern in [
        "(x 1)",
        "(x t)",
        "(x -2)",
        "(x -.5)",
        "(x +.5)",
        "(x cl:nil)",
        "(x cl:t)",
    ] {
        let input = format!("(loop for {pattern} in xs collect x)");
        let table = build(&input);
        assert_eq!(table.bindings().count(), 0, "{pattern}");
    }
}

#[test]
fn simple_parameters_resolve_in_all_ten_dialects() {
    for dialect in [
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
    ] {
        let input = match dialect {
            Dialect::CommonLisp
            | Dialect::EmacsLisp
            | Dialect::Lfe
            | Dialect::Scheme
            | Dialect::Racket => "(lambda (x) x)",
            _ => "(fn [x] x)",
        };
        let table = build_in(dialect, input);
        let binding = table
            .resolve(key(input, "x", 1))
            .unwrap_or_else(|| panic!("{dialect:?}: reference unresolved"));
        assert_eq!(
            table.binding(binding).definition(),
            key_span(input, "x", 0),
            "{dialect:?}"
        );
    }
}

#[test]
fn compiler_macro_reference_classification_preserves_existing_resolve() {
    let input = "(define-compiler-macro render (&environment env) (list env))";
    let table = build(input);
    let reference = key(input, "env", 2);
    assert_eq!(table.resolve(reference), None);
    assert!(matches!(
        table.classify(reference),
        ReferenceClassification::Resolved { .. }
    ));
}

#[test]
fn compiler_macro_default_classification_preserves_existing_resolve() {
    let input = "(let ((x 1)) (define-compiler-macro f (&optional (a x)) a))";
    let table = build(input);
    let reference = key(input, "x", 1);
    assert_eq!(table.resolve(reference), None);
    assert!(matches!(
        table.classify(reference),
        ReferenceClassification::Resolved { .. }
    ));
}

#[test]
fn scheme_function_head_classification_preserves_existing_resolve() {
    let input = "(let ((function 1) (x 2)) (function x))";
    let table = build_in(Dialect::Scheme, input);
    let reference = key(input, "function", 1);
    assert_eq!(table.resolve(reference), None);
    assert!(matches!(
        table.classify(reference),
        ReferenceClassification::Resolved { .. }
    ));
}
