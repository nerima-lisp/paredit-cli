use std::cell::Cell;
use std::collections::BTreeMap;

use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_cli::shared::apply_byte_span_edits;
use paredit_core_semantics::semantics::value::service::literal_value;
use paredit_core_syntax::{
    dialect::Dialect,
    sexpr::{ByteSpan, ExpressionKind, ExpressionView, ReaderPrefix, SyntaxTree},
};
use paredit_dev_test_support::{
    enumerate::{Lexicon, enumerate_sexprs},
    generate::document_strategy,
    lint::{lint_corpus, run_catalog},
};
use proptest::test_runner::{Config, FileFailurePersistence, TestCaseError, TestRunner};

const PREFIX_REMOVAL_RULES: &[(&str, ReaderPrefix, &str, &str)] = &[
    (
        "elisp-quoted-lambda",
        ReaderPrefix::Quote,
        "prefix removal",
        "turn a quoted lambda list into a closure",
    ),
    (
        "redundant-funcall",
        ReaderPrefix::Function,
        "prefix removal",
        "replace a sharp-quoted funcall with a direct call",
    ),
    (
        "redundant-apply",
        ReaderPrefix::Function,
        "prefix removal",
        "replace a sharp-quoted apply with a direct call",
    ),
    (
        "sharp-quoted-lambda",
        ReaderPrefix::Function,
        "prefix removal",
        "drop a redundant function prefix before lambda",
    ),
];

const QUOTED_ARGUMENT_RULES: &[(&str, &str, &str)] = &[(
    "typep-predicate",
    "quoted argument replacement",
    "replace a quoted type argument with its dedicated predicate",
)];

const MEASURED_QUOTED_RULES: &[(&str, &str, &str)] = &[(
    "single-operand-arithmetic",
    "measured quoted code",
    "quote_guard_tests.rs documents measured live-code templates and eval forms",
)];

fn views(root: &ExpressionView) -> Vec<&ExpressionView> {
    let mut result = Vec::new();
    let mut pending = vec![root];
    while let Some(view) = pending.pop() {
        result.push(view);
        pending.extend(view.children.iter().rev());
    }
    result
}

// Hy's ~(...) and Carp's %/%@ are not reader unquote nodes, so this
// reader-prefix property cannot classify those spellings as code escapes.
fn code_escapes(root: &ExpressionView) -> Vec<ByteSpan> {
    let mut escapes = Vec::new();
    let mut pending = vec![(root, false)];
    while let Some((view, inherited_data)) = pending.pop() {
        let mut data = inherited_data;
        let mut escaped = false;
        for prefix in &view.reader_prefixes {
            match prefix {
                ReaderPrefix::Quote | ReaderPrefix::Quasiquote | ReaderPrefix::Function => {
                    data = true;
                }
                ReaderPrefix::Unquote | ReaderPrefix::UnquoteSplicing | ReaderPrefix::ReadEval
                    if data =>
                {
                    escaped = true;
                    data = false;
                }
                _ => {}
            }
        }
        if escaped {
            escapes.push(view.span);
        }
        pending.extend(view.children.iter().map(|child| (child, data)));
    }
    escapes
}

fn inventory<'a>(
    root: &'a ExpressionView,
    source: &'a str,
) -> (
    BTreeMap<&'a str, usize>,
    BTreeMap<&'a str, Vec<&'a ExpressionView>>,
) {
    let mut prefixed = BTreeMap::new();
    let mut bare: BTreeMap<&str, Vec<&ExpressionView>> = BTreeMap::new();
    for view in views(root) {
        if view.kind == ExpressionKind::Root {
            continue;
        }
        let text = &source[view.span.as_range()];
        if view.reader_prefixes.is_empty() {
            bare.entry(text).or_default().push(view);
        } else {
            *prefixed.entry(text).or_default() += 1;
        }
    }
    (prefixed, bare)
}

fn check_preservation(
    dialect: Dialect,
    source: &str,
    fixed: &str,
    rule: &str,
    finding: ByteSpan,
    edits: &[(ByteSpan, String)],
) -> Result<usize, String> {
    let before = SyntaxTree::parse_with_dialect(source, dialect).map_err(|e| e.to_string())?;
    let after = SyntaxTree::parse_with_dialect(fixed, dialect).map_err(|e| e.to_string())?;
    let before_root = before.root_view();
    let after_root = after.root_view();
    let (old_prefixed, old_bare) = inventory(&before_root, source);
    let (new_prefixed, new_bare) = inventory(&after_root, fixed);
    let mut ordered = edits.to_vec();
    ordered.sort_by_key(|(span, _)| span.start().get());
    let mut delta = 0_isize;
    let mut output_edits = Vec::new();
    let mut old_cursor = 0;
    let mut new_cursor = 0;
    for (span, text) in &ordered {
        let start = span
            .start()
            .get()
            .checked_add_signed(delta)
            .ok_or("invalid output offset")?;
        let end = start + text.len();
        if source.get(old_cursor..span.start().get()) != fixed.get(new_cursor..start)
            || fixed.get(start..end) != Some(text.as_str())
        {
            return Err(format!("{rule} changed bytes outside its replacements"));
        }
        output_edits.push((*span, start..end));
        old_cursor = span.end().get();
        new_cursor = end;
        delta += text.len() as isize - span.len() as isize;
    }
    if source.get(old_cursor..) != fixed.get(new_cursor..) {
        return Err(format!("{rule} changed bytes outside its replacements"));
    }
    let after_views = views(&after_root);
    let escapes = code_escapes(&before_root);
    let all_views = views(&before_root);
    let allowed_span = all_views
        .iter()
        .find(|view| {
            finding.contains_span(view.span)
                && edits.iter().any(|(edit, _)| {
                    edit.start().get() < view.span.end().get()
                        && view.span.start().get() < edit.end().get()
                })
                && PREFIX_REMOVAL_RULES.iter().any(|(name, prefix, _, _)| {
                    *name == rule && view.reader_prefixes.as_slice() == [*prefix]
                })
        })
        .map(|view| view.span);
    let mut checked = 0;
    for &view in &all_views {
        if view.reader_prefixes.is_empty() {
            continue;
        }
        if escapes.iter().any(|escape| escape.contains_span(view.span)) {
            continue;
        }
        checked += 1;
        let relevant: Vec<_> = edits
            .iter()
            .filter(|(edit, _)| {
                edit.start().get() < view.span.end().get()
                    && view.span.start().get() < edit.end().get()
            })
            .collect();
        if relevant.is_empty()
            || relevant.iter().all(|(edit, _)| {
                escapes
                    .iter()
                    .any(|escape| view.span.contains_span(*escape) && escape.contains_span(*edit))
            })
        {
            continue;
        }
        // The measured exception only permits edits inside the reported expression.
        // Prefixes wholly contained by an edit still receive the normal checks.
        if MEASURED_QUOTED_RULES
            .iter()
            .any(|(name, _, _)| *name == rule)
            && relevant.iter().all(|(edit, _)| {
                finding.contains_span(*edit)
                    && view.span.contains_span(*edit)
                    && !edit.contains_span(view.span)
            })
        {
            continue;
        }
        let quoted_argument = view.reader_prefixes.as_slice() == [ReaderPrefix::Quote]
            && QUOTED_ARGUMENT_RULES
                .iter()
                .any(|(name, _, _)| *name == rule)
            && edits.iter().any(|(edit, _)| edit.contains_span(view.span))
            && all_views.iter().any(|parent| {
                (parent.span == finding || parent.content_span == finding)
                    && parent.children.iter().any(|child| child.span == view.span)
            });
        let full = &source[view.span.as_range()];
        if new_prefixed.get(full).copied().unwrap_or(0) >= old_prefixed[full] {
            continue;
        }
        if view.reader_prefixes.iter().any(|prefix| {
            matches!(
                prefix,
                ReaderPrefix::Quote | ReaderPrefix::Quasiquote | ReaderPrefix::Function
            )
        }) && allowed_span != Some(view.span)
            && !quoted_argument
            && relevant
                .iter()
                .any(|(edit, _)| view.span.contains_span(*edit) && !edit.contains_span(view.span))
        {
            return Err(format!(
                "{rule} changed the inside of protected expression {full:?} in {dialect:?}"
            ));
        }
        let datum = &source[view.content_span.as_range()];
        let before_count = old_bare.get(datum).map_or(0, Vec::len);
        let new = new_bare.get(datum).map_or(&[][..], Vec::as_slice);
        if allowed_span == Some(view.span) && new.len() <= before_count {
            return Err(format!(
                "{rule} changed the content of its prefix-removal target {full:?}"
            ));
        }
        if allowed_span != Some(view.span) && !quoted_argument {
            for (old_span, output_span) in &output_edits {
                if old_span.start().get() >= view.span.end().get()
                    || view.span.start().get() >= old_span.end().get()
                {
                    continue;
                }
                let nonliteral = after_views.iter().any(|node| {
                    node.kind != ExpressionKind::Root
                        && node.reader_prefixes.is_empty()
                        && output_span.start <= node.span.start().get()
                        && node.span.end().get() <= output_span.end
                        && literal_value(dialect, node).is_none()
                });
                if nonliteral {
                    return Err(format!(
                        "{rule} replaced protected expression {full:?} with nonliteral text in {dialect:?}"
                    ));
                }
            }
        }
        if new.len() <= before_count {
            continue;
        }
        let self_evaluating = view.kind == ExpressionKind::Atom
            && new
                .iter()
                .any(|node| literal_value(dialect, node).is_some());
        let allowed_quote = allowed_span == Some(view.span);
        if !self_evaluating && !allowed_quote && !quoted_argument {
            return Err(format!(
                "{rule} stripped prefix from {full:?} in {dialect:?}"
            ));
        }
    }
    Ok(checked)
}

fn check_source(dialect: Dialect, source: &str) -> Result<usize, String> {
    let mut count = 0;
    for outcome in run_catalog(CATALOG, head_index(), dialect, source) {
        let (finding, fix) = outcome.into_parts();
        let Some(fix) = fix else { continue };
        let edits: Vec<_> = fix
            .replacements()
            .map(|edit| (edit.span(), edit.text().to_owned()))
            .collect();
        let fixed =
            apply_byte_span_edits(source, edits.clone()).map_err(|error| error.to_string())?;
        count += check_preservation(dialect, source, &fixed, finding.rule, finding.span, &edits)
            .map_err(|error| {
                format!(
                    "{} {dialect:?} finding {:?}, edits {edits:?}: {error}",
                    finding.rule, finding.span
                )
            })?;
    }
    Ok(count)
}

#[test]
fn preservation_controls() {
    use paredit_core_syntax::sexpr::ByteOffset;
    let span = |end| ByteSpan::new(ByteOffset::new(0), ByteOffset::new(end));
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            "'5",
            "5",
            "any",
            span(2),
            &[(span(2), "5".to_owned())]
        )
        .is_ok()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            "'(a b)",
            "",
            "any",
            span(6),
            &[(span(6), String::new())]
        )
        .is_ok()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            "'(a b)",
            "(a b)",
            "any",
            span(6),
            &[(span(6), "(a b)".to_owned())]
        )
        .is_err()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            "'(a b)",
            "(a c)",
            "any",
            span(6),
            &[(span(6), "(a c)".to_owned())]
        )
        .is_err()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            "'(a b) (a c)",
            "(a c)",
            "any",
            span(6),
            &[(span(7), String::new())]
        )
        .is_ok()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            "'(a b) '(a b)",
            "'(a b) (a b)",
            "any",
            span(13),
            &[(span(13), "'(a b) (a b)".to_owned())]
        )
        .is_err()
    );
    assert!(
        check_preservation(
            Dialect::EmacsLisp,
            "'(lambda (n) n)",
            "(lambda (n) n)",
            "elisp-quoted-lambda",
            span(15),
            &[(span(15), "(lambda (n) n)".to_owned())]
        )
        .is_ok()
    );
    assert!(
        check_preservation(
            Dialect::EmacsLisp,
            "'(lambda (n) 'n)",
            "(lambda (n) n)",
            "elisp-quoted-lambda",
            span(16),
            &[(span(16), "(lambda (n) n)".to_owned())]
        )
        .is_err()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            "(funcall #'g x)",
            "(g x)",
            "redundant-funcall",
            span(15),
            &[(span(15), "(g x)".to_owned())]
        )
        .is_ok()
    );
    let vector_atom = "#('0)";
    let vector_edit = ByteSpan::new(ByteOffset::new(2), ByteOffset::new(4));
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            vector_atom,
            "#(0)",
            "redundant-quote",
            vector_edit,
            &[(vector_edit, "0".to_owned())]
        )
        .is_ok()
    );
    let measured = "'(+ x)";
    let edit = ByteSpan::new(ByteOffset::new(1), ByteOffset::new(measured.len()));
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            measured,
            "'x",
            "single-operand-arithmetic",
            span(measured.len()),
            &[(edit, "x".to_owned())]
        )
        .is_ok()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            measured,
            "'x",
            "other-rule",
            span(measured.len()),
            &[(edit, "x".to_owned())]
        )
        .is_err()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            measured,
            "'y",
            "single-operand-arithmetic",
            span(measured.len()),
            &[(edit, "x".to_owned())]
        )
        .is_err()
    );
    let outside = "'(+ x) z";
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            outside,
            "'x q",
            "single-operand-arithmetic",
            span(measured.len()),
            &[(edit, "x".to_owned())]
        )
        .is_err()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            measured,
            "'(",
            "single-operand-arithmetic",
            span(measured.len()),
            &[(edit, "(".to_owned())]
        )
        .is_err()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            measured,
            "'x",
            "single-operand-arithmetic",
            span(1),
            &[(edit, "x".to_owned())]
        )
        .is_err()
    );
    let typep = "(typep x 'string)";
    let whole = span(typep.len());
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            typep,
            "(stringp x)",
            "typep-predicate",
            whole,
            &[(whole, "(stringp x)".to_owned())]
        )
        .is_ok()
    );
    let nested = "(typep x (foo 'string))";
    let whole = span(nested.len());
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            nested,
            "(stringp x)",
            "typep-predicate",
            whole,
            &[(whole, "(stringp x)".to_owned())]
        )
        .is_err()
    );
    for (source, fixed, before, after) in [
        ("`(a ,(+ 1 2))", "`(a ,(1+ 2))", "(+ 1 2)", "(1+ 2)"),
        ("`(a ,@(+ 1 2))", "`(a ,@(1+ 2))", "(+ 1 2)", "(1+ 2)"),
        ("`(a #.(+ 1 2))", "`(a #.(1+ 2))", "(+ 1 2)", "(1+ 2)"),
    ] {
        let start = source.find(before).unwrap();
        let edit = ByteSpan::new(
            ByteOffset::new(start),
            ByteOffset::new(start + before.len()),
        );
        assert!(
            check_preservation(
                Dialect::CommonLisp,
                source,
                fixed,
                "any",
                edit,
                &[(edit, after.to_owned())]
            )
            .is_ok()
        );
    }
}

#[test]
fn preservation_on_seeds() {
    let mut cases = 0;
    let mut checked = 0;
    lint_corpus(
        CATALOG,
        include_str!("fixtures/lint_golden/broad.lisp"),
        include_str!("fixtures/lint_golden/emacs-lisp.el"),
    )
    .replay_all(|seed| {
        checked += check_source(seed.dialect, &seed.text)?;
        cases += 1;
        Ok::<_, String>(())
    })
    .unwrap();
    let seeds = cases;
    for dialect in Dialect::ALL {
        let lexicon = Lexicon::small(dialect);
        for source in enumerate_sexprs(&lexicon, 1) {
            checked += check_source(dialect, &source).unwrap();
            cases += 1;
        }
    }
    println!(
        "prefix preservation: {seeds} seeds, {} enumerated, {checked} prefix occurrences",
        cases - seeds
    );
    println!("prefix removal rules: {PREFIX_REMOVAL_RULES:?}");
    println!("quoted argument rules: {QUOTED_ARGUMENT_RULES:?}");
    println!("measured quoted code rules: {MEASURED_QUOTED_RULES:?}");
}

#[test]
fn preservation_on_generated_inputs() {
    let cases = Cell::new(0);
    let checked = Cell::new(0);
    for dialect in Dialect::ALL {
        let mut runner = TestRunner::new(Config {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                "proptest-regressions/lint_prefix_properties.txt",
            ))),
            ..Config::default()
        });
        runner
            .run(&document_strategy(dialect), |source| {
                checked.set(
                    checked.get() + check_source(dialect, &source).map_err(TestCaseError::fail)?,
                );
                cases.set(cases.get() + 1);
                Ok(())
            })
            .unwrap();
    }
    println!(
        "prefix preservation: {} generated, {} prefix occurrences",
        cases.get(),
        checked.get()
    );
}
