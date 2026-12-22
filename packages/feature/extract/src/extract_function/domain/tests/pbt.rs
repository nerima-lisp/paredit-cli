use paredit_core_syntax::dialect::Dialect;
use paredit_core_syntax::sexpr::Path;
use paredit_core_syntax::sexpr::SymbolName;
use paredit_core_syntax::sexpr::SyntaxTree;
use paredit_dev_test_support::strategies::symbol_strategy_excluding;
use proptest::prelude::*;

use super::*;

const RESERVED_SYMBOLS: &[&str] = &[
    "let", "let*", "lambda", "fn", "defun", "defmacro", "nil", "t", "true", "false",
];

fn symbol_strategy() -> impl Strategy<Value = String> {
    symbol_strategy_excluding(RESERVED_SYMBOLS)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn pbt_lisp_one_extracts_a_free_callable_and_rejects_legacy_inference(
        callable in prop::sample::select(vec!["f", "handler", "transform", "map"]),
    ) {
        for dialect in [Dialect::Clojure, Dialect::Hy, Dialect::Carp, Dialect::Janet, Dialect::Fennel] {
            let head = if dialect == Dialect::Fennel { "fn" } else { "defn" };
            let input = format!("({head} g [{callable} value] ({callable} value 42))");
            let tree = SyntaxTree::parse_with_dialect(&input, dialect).expect("parse generated call");
            let selection = tree.select_path(&Path::from_indexes(vec![0, 3])).expect("select call");
            let mut broken = Vec::new();
            super::sensitivity::legacy_infer(&selection.view(), false, &mut broken);
            let plan = plan_extract_function(ExtractFunctionRequest {
                input: &input, selection, path: Some(Path::from_indexes(vec![0, 3])), dialect,
                name: SymbolName::new("extracted").expect("symbol"), explicit_params: Vec::new(),
                infer_params: true, insert: ExtractFunctionInsert::Append, anchor_path: None,
            }).expect("plan extraction");
            let expected = vec![callable.to_owned(), "value".to_owned()];
            prop_assert_eq!(&plan.inferred_params, &expected, "{:?}", dialect);
            prop_assert_ne!(&broken, &expected, "legacy inference must fail for {:?}", dialect);

            let input = format!("(let [{callable} source value seed] ({callable} value 42))");
            let tree = SyntaxTree::parse_with_dialect(&input, dialect).expect("parse let");
            let selection = tree.select_path(&Path::from_indexes(vec![0, 2])).expect("select let body");
            let plan = plan_extract_function(ExtractFunctionRequest {
                input: &input, selection, path: Some(Path::from_indexes(vec![0, 2])), dialect,
                name: SymbolName::new("extracted").expect("symbol"), explicit_params: Vec::new(),
                infer_params: true, insert: ExtractFunctionInsert::Append, anchor_path: None,
            }).expect("plan let extraction");
            prop_assert_eq!(&plan.inferred_params, &expected, "let: {:?}", dialect);
        }
    }

    #[test]
    fn pbt_infers_each_free_symbol_once_and_excludes_bound_symbols(
        outer_a in symbol_strategy(),
        outer_b in symbol_strategy(),
        local in symbol_strategy(),
    ) {
        prop_assume!(outer_a != outer_b);
        prop_assume!(outer_a != local);
        prop_assume!(outer_b != local);

        let input = format!("(+ {outer_a} {outer_b} (let (({local} {outer_a})) (+ {local} {outer_b})))");
        let tree = SyntaxTree::parse(&input).expect("parse generated input");
        let selection = tree
            .select_path(&Path::from_indexes(vec![0]))
            .expect("select generated input");

        let inferred = infer_extract_function_params(Dialect::CommonLisp, &selection.view(), &[]);

        prop_assert_eq!(inferred, vec![outer_a, outer_b]);
    }

    #[test]
    fn pbt_explicit_params_are_not_inferred_again(
        outer_a in symbol_strategy(),
        outer_b in symbol_strategy(),
    ) {
        prop_assume!(outer_a != outer_b);

        let input = format!("(+ {outer_a} {outer_b} {outer_a})");
        let tree = SyntaxTree::parse(&input).expect("parse generated input");
        let selection = tree
            .select_path(&Path::from_indexes(vec![0]))
            .expect("select generated input");
        let explicit = vec![outer_a];

        let inferred = infer_extract_function_params(Dialect::CommonLisp, &selection.view(), &explicit);

        prop_assert_eq!(inferred, vec![outer_b]);
    }

    #[test]
    fn pbt_planned_extract_function_output_remains_parseable(
        outer_a in symbol_strategy(),
        outer_b in symbol_strategy(),
    ) {
        prop_assume!(outer_a != outer_b);

        let input = format!("(defun source () (+ {outer_a} {outer_b}))");
        let tree = SyntaxTree::parse(&input).expect("parse generated input");
        let selection = tree
            .select_path(&Path::from_indexes(vec![0, 3]))
            .expect("select generated input");

        let plan = plan_extract_function(ExtractFunctionRequest {
            input: &input,
            selection,
            path: Some(Path::from_indexes(vec![0, 3])),
            dialect: Dialect::CommonLisp,
            name: SymbolName::new("extracted").expect("symbol fixture"),
            explicit_params: Vec::new(),
            infer_params: true,
            insert: ExtractFunctionInsert::Append,
            anchor_path: None,
        })
        .expect("plan generated extraction");

        prop_assert!(SyntaxTree::parse(&plan.rewritten).is_ok());
        prop_assert_eq!(plan.params, vec![outer_a, outer_b]);
    }
}

#[test]
fn lisp_one_keeps_unbound_call_heads_and_internal_bindings_out_of_parameters() {
    for dialect in [
        Dialect::Clojure,
        Dialect::Hy,
        Dialect::Carp,
        Dialect::Janet,
        Dialect::Fennel,
    ] {
        for (body, expected) in [
            ("(when predicate x)", vec!["predicate", "x"]),
            ("(qualified/name x)", vec!["x"]),
            ("(let [f source] (f x))", vec!["source", "x"]),
        ] {
            let head = if dialect == Dialect::Fennel {
                "fn"
            } else {
                "defn"
            };
            let input = format!("({head} g [f x] {body})");
            let tree = SyntaxTree::parse_with_dialect(&input, dialect).expect("parse");
            let selection = tree
                .select_path(&Path::from_indexes(vec![0, 3]))
                .expect("select");
            let plan = plan_extract_function(ExtractFunctionRequest {
                input: &input,
                selection,
                path: Some(Path::from_indexes(vec![0, 3])),
                dialect,
                name: SymbolName::new("extracted").expect("symbol"),
                explicit_params: Vec::new(),
                infer_params: true,
                insert: ExtractFunctionInsert::Append,
                anchor_path: None,
            })
            .expect("plan extraction");
            assert_eq!(plan.inferred_params, expected, "{dialect:?}: {body}");
        }
    }
}
