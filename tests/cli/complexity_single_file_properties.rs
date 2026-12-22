use paredit_core_cli::shared::apply_disjoint_replacements_with_parse_count;
use paredit_core_semantics::semantics::binding::build_binding_table;
use paredit_core_semantics::semantics::value::{Value, ValueTable, evaluate_constants_with_steps};
use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::{
    ByteOffset, ByteSpan, ExpressionKind, ExpressionView, SyntaxTree,
};

fn linear(counts: &[usize]) -> bool {
    counts.windows(2).all(|pair| pair[1] * 2 <= pair[0] * 9)
}

#[test]
fn constant_evaluation_counts_reject_quadratic_revisits() {
    fn uncached(view: &ExpressionView) -> usize {
        if view.kind == ExpressionKind::List {
            1 + uncached(&view.children[2])
        } else {
            1
        }
    }
    let mut actual = Vec::new();
    let mut broken = Vec::new();
    for depth in [16, 64, 256] {
        let source = format!("{}x{}", "(+ 1 ".repeat(depth), ")".repeat(depth));
        let tree = SyntaxTree::parse_with_dialect(&source, Dialect::CommonLisp).expect("parse");
        let root = tree.root_view();
        let bindings = build_binding_table(Dialect::CommonLisp, &root, &source);
        let values = ValueTable::default();
        let mut view = &root.children[0];
        let mut views = Vec::new();
        let mut revisits = 0;
        for _ in 0..depth {
            revisits += uncached(view);
            views.push(view);
            view = &view.children[2];
        }
        let (results, steps) =
            evaluate_constants_with_steps(Dialect::CommonLisp, &views, &bindings, &values);
        assert!(results.iter().all(|value| **value == Value::Unknown));
        actual.push(steps);
        broken.push(revisits);
    }
    assert!(linear(&actual), "evaluation calls: {actual:?}");
    assert!(!linear(&broken), "uncached traversal: {broken:?}");
    eprintln!("evaluation calls: {actual:?}; uncached visits: {broken:?}");
}

#[test]
fn reindent_counts_reject_repeated_prefix_scans() {
    fn repeated_prefix_scans(prefixes: usize, lines: usize) -> usize {
        let mut steps = 0;
        for _ in 0..lines {
            for _ in 0..prefixes {
                steps += 1;
            }
        }
        steps
    }
    let mut actual = Vec::new();
    let mut broken = Vec::new();
    for size in [128, 512, 2048] {
        let source = format!("({}\"a\n{}\")", "'".repeat(size), "x\n".repeat(size));
        let tree = SyntaxTree::parse_with_dialect(&source, Dialect::CommonLisp).expect("parse");
        let span = tree.top_level_span_containing(0).expect("form");
        let (result, steps) = tree.reindent_with_steps(span, 2);
        assert_eq!(result, source);
        actual.push(steps);
        broken.push(repeated_prefix_scans(size, size));
    }
    assert!(linear(&actual), "reindent work: {actual:?}");
    assert!(!linear(&broken), "repeated prefix scans: {broken:?}");
    eprintln!("reindent work: {actual:?}; repeated scans: {broken:?}");
}

#[test]
fn deeply_nested_multiline_string_has_linear_navigation_work() {
    fn broken_root_search(depth: usize, lines: usize) -> usize {
        let mut visits = 0;
        for _ in 0..lines {
            for _ in 0..depth {
                visits += 1;
            }
        }
        visits
    }
    let mut actual = Vec::new();
    let mut broken = Vec::new();
    for depth in [16, 64, 256] {
        let source = format!(
            "{}\"a\n{}\"{}",
            "(".repeat(depth),
            "x\n".repeat(depth),
            ")".repeat(depth)
        );
        let tree = SyntaxTree::parse_with_dialect(&source, Dialect::CommonLisp).expect("parse");
        let span = tree.top_level_span_containing(0).expect("form");
        let (result, steps) = tree.reindent_with_steps(span, 2);
        assert_eq!(result, source);
        actual.push(steps);
        broken.push(broken_root_search(depth, depth));
    }
    assert!(linear(&actual), "navigation work: {actual:?}");
    assert!(!linear(&broken), "repeated root searches: {broken:?}");
    eprintln!("navigation work: {actual:?}; repeated root searches: {broken:?}");
}

#[test]
fn disjoint_all_edits_bound_reparses_and_reject_quadratic_reparsing() {
    fn broken(source: &str, edits: &[(ByteSpan, String)]) -> (String, usize) {
        let mut text = source.to_owned();
        let mut reparses = 0;
        for (span, replacement) in edits.iter().rev() {
            for _ in edits {
                SyntaxTree::parse(&text).expect("broken implementation reparses");
                reparses += 1;
            }
            text.replace_range(span.as_range(), replacement);
        }
        (text, reparses)
    }
    let mut actual = Vec::new();
    let mut faulty = Vec::new();
    for size in [16, 64, 256] {
        let source = format!("({})", "a ".repeat(size));
        let edits: Vec<_> = (0..size)
            .map(|i| {
                let start = 1 + i * 2;
                (
                    ByteSpan::new(ByteOffset::new(start), ByteOffset::new(start + 1)),
                    "b".to_owned(),
                )
            })
            .collect();
        let (result, reparses) = apply_disjoint_replacements_with_parse_count(
            &source,
            edits.clone(),
            Dialect::CommonLisp,
        )
        .expect("batch");
        let (broken_result, broken_reparses) = broken(&source, &edits);
        assert_eq!(result, broken_result);
        assert_eq!(result, format!("({})", "b ".repeat(size)));
        actual.push(reparses);
        faulty.push(broken_reparses);
    }
    assert!(linear(&actual), "batch reparses: {actual:?}");
    assert!(!linear(&faulty), "repeated reparses: {faulty:?}");
    eprintln!("batch reparses: {actual:?}; broken reparses: {faulty:?}");
}
