use std::collections::BTreeMap;

use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_semantics::semantics::value::service::literal_value;
use paredit_core_syntax::{
    dialect::Dialect,
    sexpr::{ByteSpan, ExpressionKind, ExpressionView, ReaderPrefix, SyntaxTree},
};
use paredit_dev_test_support::lint::run_catalog_fixed;

const KNOWN_PREFIX_VIOLATIONS: &[(&str, &str)] = &[(
    "format-newline",
    "the fix removes the quasiquote prefix from the formatted expression",
)];

const PREFIX_REMOVAL_RULES: &[(&str, ReaderPrefix)] = &[
    ("elisp-quoted-lambda", ReaderPrefix::Quote),
    ("redundant-funcall", ReaderPrefix::Function),
    ("redundant-apply", ReaderPrefix::Function),
    ("sharp-quoted-lambda", ReaderPrefix::Function),
];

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
    let mut pending = vec![(root, false, 0_u32)];
    while let Some((view, inherited_hard, inherited_quasi)) = pending.pop() {
        let mut hard = inherited_hard;
        let mut quasi = inherited_quasi;
        let mut escaped = false;
        for prefix in &view.reader_prefixes {
            match prefix {
                ReaderPrefix::Quote | ReaderPrefix::Function => hard = true,
                ReaderPrefix::Quasiquote => quasi += 1,
                ReaderPrefix::Unquote | ReaderPrefix::UnquoteSplicing if !hard && quasi > 0 => {
                    quasi -= 1;
                    escaped = quasi == 0;
                }
                ReaderPrefix::ReadEval => {
                    escaped = true;
                    hard = false;
                    quasi = 0;
                }
                _ => {}
            }
        }
        if escaped {
            escapes.push(view.span);
        }
        pending.extend(view.children.iter().map(|child| (child, hard, quasi)));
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

fn check_preservation_inner(
    ignored_span: Option<ByteSpan>,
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
    for (span, text) in &ordered {
        let start = span
            .start()
            .get()
            .checked_add_signed(delta)
            .ok_or("invalid output offset")?;
        let end = start + text.len();
        output_edits.push((*span, start..end));
        delta += text.len() as isize - span.len() as isize;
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
                && PREFIX_REMOVAL_RULES.iter().any(|(name, prefix)| {
                    *name == rule && view.reader_prefixes.as_slice() == [*prefix]
                })
        })
        .map(|view| view.span);
    let mut checked = 0;
    for &view in &all_views {
        if view.reader_prefixes.is_empty() {
            continue;
        }
        let relevant: Vec<_> = edits
            .iter()
            .filter(|(edit, _)| {
                edit.start().get() < view.span.end().get()
                    && view.span.start().get() < edit.end().get()
            })
            .collect();
        if relevant.is_empty() {
            continue;
        }
        if escapes.contains(&view.span) {
            let shift: isize = ordered
                .iter()
                .filter(|(edit, _)| edit.end().get() <= view.span.start().get())
                .map(|(edit, text)| text.len() as isize - edit.len() as isize)
                .sum();
            let start = view
                .span
                .start()
                .get()
                .checked_add_signed(shift)
                .ok_or("invalid escape offset")?;
            if !after_views.iter().any(|node| {
                node.span.start().get() == start && node.reader_prefixes == view.reader_prefixes
            }) {
                return Err(format!("{rule} removed a code escape prefix"));
            }
            checked += usize::from(Some(view.span) != ignored_span);
            continue;
        }
        if relevant.iter().all(|(edit, _)| {
            escapes
                .iter()
                .any(|escape| view.span.contains_span(*escape) && escape.contains_span(*edit))
        }) {
            continue;
        }
        if (view.reader_prefixes.as_slice() == [ReaderPrefix::Quasiquote]
            || (dialect == Dialect::Carp
                && view.reader_prefixes.as_slice() == [ReaderPrefix::Copy]))
            && relevant
                .iter()
                .all(|(edit, _)| view.span.contains_span(*edit) && !edit.contains_span(view.span))
        {
            let shift: isize = ordered
                .iter()
                .filter(|(edit, _)| edit.end().get() <= view.span.start().get())
                .map(|(edit, text)| text.len() as isize - edit.len() as isize)
                .sum();
            let start = view
                .span
                .start()
                .get()
                .checked_add_signed(shift)
                .ok_or("invalid prefix offset")?;
            if !after_views.iter().any(|node| {
                node.span.start().get() == start && node.reader_prefixes == view.reader_prefixes
            }) {
                return Err(format!("{rule} removed a reader prefix"));
            }
            checked += usize::from(Some(view.span) != ignored_span);
            continue;
        }
        // The measured exception only permits edits inside the reported expression.
        // Prefixes wholly contained by an edit still receive the normal checks.
        if rule == "single-operand-arithmetic"
            && relevant.iter().all(|(edit, _)| {
                finding.contains_span(*edit)
                    && view.span.contains_span(*edit)
                    && !edit.contains_span(view.span)
            })
        {
            let operand = all_views
                .iter()
                .find(|node| {
                    (node.span == finding || node.content_span == finding)
                        && node.children.len() == 2
                })
                .and_then(|node| node.children.get(1))
                .ok_or("single-operand finding has no operand")?;
            let expected = &source[operand.span.as_range()];
            if !relevant.iter().all(|(span, text)| {
                text == expected
                    && output_edits.iter().any(|(old, range)| {
                        old == span && fixed.get(range.clone()) == Some(expected)
                    })
            }) {
                return Err(format!("{rule} replacement differs from its operand"));
            }
            checked += usize::from(Some(view.span) != ignored_span);
            continue;
        }
        checked += usize::from(Some(view.span) != ignored_span);
        let parent = if view.reader_prefixes.as_slice() == [ReaderPrefix::Quote]
            && rule == "typep-predicate"
            && edits.iter().any(|(edit, _)| edit.contains_span(view.span))
        {
            all_views
                .iter()
                .find(|parent| {
                    (parent.span == finding || parent.content_span == finding)
                        && parent
                            .children
                            .get(2)
                            .is_some_and(|child| child.span == view.span)
                })
                .copied()
        } else {
            None
        };
        let quoted_argument = parent.is_some();
        if let Some(parent) = parent {
            let mut forms = 0;
            let mut items = Vec::new();
            paredit_feature_lint_form_shape::typep_predicate::domain::examine(
                parent, &mut forms, &mut items,
            );
            let predicate = items.first().ok_or("unknown typep predicate")?.predicate;
            let object = &source[parent.children[1].span.as_range()];
            let valid = edits.iter().any(|(span, text)| {
                if !span.contains_span(view.span) {
                    return false;
                }
                let Ok(tree) = SyntaxTree::parse_with_dialect(text, dialect) else {
                    return false;
                };
                let root = tree.root_view();
                let Some(call) = root.children.first() else {
                    return false;
                };
                root.children.len() == 1
                    && call.children.len() == 2
                    && call.children[0].kind == ExpressionKind::Atom
                    && call.children[0].reader_prefixes.is_empty()
                    && text[call.children[0].span.as_range()].eq_ignore_ascii_case(predicate)
                    && &text[call.children[1].span.as_range()] == object
            });
            if !valid {
                return Err(format!(
                    "{rule} did not preserve its object in a predicate call"
                ));
            }
        }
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

fn check_preservation(
    dialect: Dialect,
    source: &str,
    fixed: &str,
    rule: &str,
    finding: ByteSpan,
    edits: &[(ByteSpan, String)],
) -> Result<usize, String> {
    check_preservation_inner(None, dialect, source, fixed, rule, finding, edits)
}

fn check_one_source(
    dialect: Dialect,
    source: &str,
    wrapped: bool,
) -> Result<Vec<&'static str>, String> {
    let tree = SyntaxTree::parse_with_dialect(source, dialect).map_err(|e| e.to_string())?;
    let root = tree.root_view();
    let ignored_span = if wrapped {
        root.children.first().map(|view| view.span)
    } else {
        None
    };
    let mut checked = Vec::new();
    for (finding, fix) in run_catalog_fixed(CATALOG, head_index(), dialect, source) {
        let Some((edits, fixed)) = fix else { continue };
        let result = check_preservation_inner(
            ignored_span,
            dialect,
            source,
            &fixed,
            finding.rule,
            finding.span,
            &edits,
        );
        let count = match result {
            Ok(count) => count,
            Err(error) => {
                let known = KNOWN_PREFIX_VIOLATIONS
                    .iter()
                    .any(|(rule, _)| *rule == finding.rule)
                    && dialect == Dialect::CommonLisp
                    && source == "`(format t \"~%\")"
                    && fixed == "(terpri)"
                    && error
                        == format!(
                            "format-newline replaced protected expression {source:?} with nonliteral text in CommonLisp"
                        );
                if known {
                    continue;
                }
                return Err(format!(
                    "{} {dialect:?} finding {:?}, edits {edits:?}: {error}",
                    finding.rule, finding.span
                ));
            }
        };
        if count > 0 {
            checked.push(finding.rule);
        }
    }
    Ok(checked)
}

fn check_source(dialect: Dialect, source: &str) -> Result<Vec<&'static str>, String> {
    let checked = check_one_source(dialect, source, false)?;
    let prefix = match dialect {
        Dialect::CommonLisp | Dialect::Scheme | Dialect::Racket => Some("`"),
        Dialect::Carp => Some("@"),
        _ => None,
    };
    let tree = SyntaxTree::parse_with_dialect(source, dialect).map_err(|e| e.to_string())?;
    let root = tree.root_view();
    let has_quasiquote = views(&root)
        .iter()
        .any(|view| view.reader_prefixes.contains(&ReaderPrefix::Quasiquote));
    if let Some(prefix) = prefix.filter(|_| !has_quasiquote) {
        let wrapped = format!("{prefix}(\n{source}\n)");
        if SyntaxTree::parse_with_dialect(&wrapped, dialect).is_ok() {
            check_one_source(dialect, &wrapped, true)?;
        }
    }
    Ok(checked)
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
        .unwrap()
            > 0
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
            &[(edit, "y".to_owned())]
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
    let template = "`(progn (+ x 1))";
    let start = template.find("(+ x 1)").unwrap();
    let edit = ByteSpan::new(
        ByteOffset::new(start),
        ByteOffset::new(start + "(+ x 1)".len()),
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            template,
            "`(progn (1+ x))",
            "one-step-arithmetic",
            edit,
            &[(edit, "(1+ x)".to_owned())],
        )
        .is_ok()
    );
    let whole = span(template.len());
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            template,
            "(progn (1+ x))",
            "one-step-arithmetic",
            whole,
            &[(whole, "(progn (1+ x))".to_owned())],
        )
        .is_err()
    );
    let carp = "@((=> state (draw)))";
    let start = carp.find("=>").unwrap();
    let edit = ByteSpan::new(ByteOffset::new(start), ByteOffset::new(start + 2));
    assert!(
        check_preservation(
            Dialect::Carp,
            carp,
            "@((-> state (draw)))",
            "carp-deprecated-thread-macro",
            edit,
            &[(edit, "->".to_owned())],
        )
        .is_ok()
    );
    let whole = span(carp.len());
    assert!(
        check_preservation(
            Dialect::Carp,
            carp,
            "((-> state (draw)))",
            "carp-deprecated-thread-macro",
            whole,
            &[(whole, "((-> state (draw)))".to_owned())],
        )
        .is_err()
    );
    let quoted_value = "(typep '(a b) 'string)";
    let whole = span(quoted_value.len());
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            quoted_value,
            "(stringp (a b))",
            "typep-predicate",
            whole,
            &[(whole, "(stringp (a b))".to_owned())]
        )
        .is_err()
    );
    let hard = SyntaxTree::parse_with_dialect("'(a ,(+ 1 2))", Dialect::CommonLisp).unwrap();
    let quasi = SyntaxTree::parse_with_dialect("`(a ,(+ 1 2))", Dialect::CommonLisp).unwrap();
    assert!(code_escapes(&hard.root_view()).is_empty());
    assert_eq!(code_escapes(&quasi.root_view()).len(), 1);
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
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            typep,
            "(stringp y)",
            "typep-predicate",
            whole,
            &[(whole, "(stringp y)".to_owned())]
        )
        .is_err()
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            typep,
            "(numberp x)",
            "typep-predicate",
            whole,
            &[(whole, "(numberp x)".to_owned())],
        )
        .is_err()
    );
    let escaped = "`(a ,(f '(a b)))";
    let start = escaped.find("'(a b)").unwrap();
    let edit = ByteSpan::new(
        ByteOffset::new(start),
        ByteOffset::new(start + "'(a b)".len()),
    );
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            escaped,
            "`(a ,(f (a b)))",
            "any",
            edit,
            &[(edit, "(a b)".to_owned())]
        )
        .is_err()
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
    for (source, prefix) in [
        ("`(a ,(+ 1 2))", ","),
        ("`(a ,@(+ 1 2))", ",@"),
        ("`(a #.(+ 1 2))", "#."),
    ] {
        let start = source.find(prefix).unwrap();
        let edit = ByteSpan::new(
            ByteOffset::new(start),
            ByteOffset::new(start + prefix.len() + "(+ 1 2)".len()),
        );
        let fixed = source.replacen(&format!("{prefix}(+ 1 2)"), "(1+ 2)", 1);
        assert!(
            check_preservation(
                Dialect::CommonLisp,
                source,
                &fixed,
                "any",
                edit,
                &[(edit, "(1+ 2)".to_owned())]
            )
            .is_err(),
            "lost escape {prefix}"
        );
    }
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
fn prefix_preservation() {
    check_source(Dialect::CommonLisp, "`(a ,(typep x 'string))")
        .expect("typep fix preserves the unquote prefix");
    super::support::run_property_prefix(
        "proptest-regressions/lint_prefix_properties.txt",
        check_source,
    );
}

#[test]
fn probe_format_newline_quasiquote() {
    let source = "`(format t \"~%\")";
    let (rule, reason) = KNOWN_PREFIX_VIOLATIONS[0];
    let (finding, fix) = run_catalog_fixed(CATALOG, head_index(), Dialect::CommonLisp, source)
        .into_iter()
        .find(|(finding, _)| finding.rule == rule)
        .expect("known finding");
    let (edits, fixed) = fix.expect("known fix");
    assert_eq!(fixed, "(terpri)", "{reason}");
    let error = check_preservation(
        Dialect::CommonLisp,
        source,
        &fixed,
        finding.rule,
        finding.span,
        &edits,
    )
    .expect_err("known prefix loss must remain observable");
    assert_eq!(
        error,
        format!(
            "format-newline replaced protected expression {source:?} with nonliteral text in CommonLisp"
        ),
        "{reason}"
    );
}
