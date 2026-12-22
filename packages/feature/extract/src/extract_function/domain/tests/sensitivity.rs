use super::*;
use paredit_core_syntax::sexpr::{ExpressionKind, ExpressionView};

pub(super) fn legacy_infer(view: &ExpressionView, call_head: bool, output: &mut Vec<String>) {
    if view.kind == ExpressionKind::Atom {
        if let Some(text) = view
            .text
            .as_deref()
            .filter(|text| !call_head && text.parse::<i64>().is_err())
        {
            output.push(text.to_owned());
        }
        return;
    }
    for (index, child) in view.children.iter().enumerate() {
        legacy_infer(child, index == 0, output);
    }
}

fn accepts(input: &str) -> bool {
    let tree = SyntaxTree::parse(input).unwrap();
    let selection = tree.select_path(&Path::from_indexes(vec![0])).unwrap();
    plan_extract_function(ExtractFunctionRequest {
        input,
        selection,
        path: Some(Path::from_indexes(vec![0])),
        dialect: Dialect::CommonLisp,
        name: SymbolName::new("helper").unwrap(),
        explicit_params: vec![],
        infer_params: true,
        insert: ExtractFunctionInsert::Append,
        anchor_path: None,
    })
    .is_ok()
}

#[test]
fn extraction_oracles_reject_broken_inference_and_missing_safety_gate() {
    let quote_input = "(list x 'foo)";
    let quote_ok = |params: &[String]| params == ["x"];
    assert!(quote_ok(&infer_at(quote_input, &[0], &[])));
    let tree = SyntaxTree::parse(quote_input).unwrap();
    let mut broken = Vec::new();
    legacy_infer(
        &tree
            .select_path(&Path::from_indexes(vec![0]))
            .unwrap()
            .view(),
        false,
        &mut broken,
    );
    assert!(
        !quote_ok(&broken),
        "legacy inference incorrectly passed quote oracle"
    );

    let scheme_input = "(f x 42)";
    let scheme_ok = |params: &[String]| params == ["f", "x"];
    assert!(scheme_ok(&infer_at_dialect(
        Dialect::Scheme,
        scheme_input,
        &[0],
        &[]
    )));
    let tree = SyntaxTree::parse_with_dialect(scheme_input, Dialect::Scheme).unwrap();
    let mut broken = Vec::new();
    legacy_infer(
        &tree
            .select_path(&Path::from_indexes(vec![0]))
            .unwrap()
            .view(),
        false,
        &mut broken,
    );
    assert!(
        !scheme_ok(&broken),
        "legacy inference incorrectly passed Scheme oracle"
    );

    let safety_ok = |accepted: bool| !accepted;
    for input in ["(setf x 3)", "(return-from outer x)"] {
        assert!(safety_ok(accepts(input)));
        let broken_without_safety_gate = |_input: &str| true;
        assert!(!safety_ok(broken_without_safety_gate(input)));
    }
}
