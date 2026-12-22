use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

use paredit_cli::lint::{CATALOG, head_index};
use paredit_core_semantics::semantics::value::service::literal_value;
use paredit_core_syntax::{
    dialect::Dialect,
    sexpr::{ByteSpan, ExpressionKind, ExpressionView, ReaderPrefix, SyntaxTree},
};
use paredit_dev_test_support::lint::run_catalog_fixed;

const KNOWN_PREFIX_VIOLATIONS: &[(&str, &str)] = &[];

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

#[derive(Clone, Copy)]
struct Prefix<'a> {
    view: &'a ExpressionView,
    spans: &'a [ByteSpan],
    index: usize,
    active: bool,
}

impl Prefix<'_> {
    fn span(self) -> ByteSpan {
        self.spans[self.index]
    }

    fn kind(self) -> ReaderPrefix {
        self.view.reader_prefixes[self.index]
    }

    fn operand(self) -> Range<usize> {
        let start = self
            .spans
            .get(self.index + 1)
            .map_or(self.view.content_span.start(), ByteSpan::start);
        start.get()..self.view.span.end().get()
    }

    fn same_token(self, other: Self, source: &str, fixed: &str) -> bool {
        self.kind() == other.kind()
            && source[self.span().as_range()] == fixed[other.span().as_range()]
    }

    fn same_operand(self, other: Self, source: &str, fixed: &str) -> bool {
        self.active == other.active
            && self.same_token(other, source, fixed)
            && source[self.operand()] == fixed[other.operand()]
    }
}

// Hy's ~(...) and Carp's %/%@ are not reader unquote nodes, so this
// reader-prefix property cannot classify those spellings as code escapes.
fn reader_prefixes<'a>(tree: &'a SyntaxTree, root: &'a ExpressionView) -> Vec<Prefix<'a>> {
    let mut prefixes = Vec::new();
    let mut pending = vec![(root, false, 0_u32)];
    while let Some((view, inherited_hard, inherited_quasi)) = pending.pop() {
        if view.reader_prefixes.is_empty() {
            pending.extend(
                view.children
                    .iter()
                    .map(|child| (child, inherited_hard, inherited_quasi)),
            );
            continue;
        }
        let spans = tree
            .select_at(view.span.start().get())
            .expect("a prefixed view's start selects its expression")
            .reader_prefix_spans();
        let mut hard = inherited_hard;
        let mut quasi = inherited_quasi;
        for (index, prefix) in view.reader_prefixes.iter().enumerate() {
            let active = match prefix {
                ReaderPrefix::Quote | ReaderPrefix::Function => {
                    hard = true;
                    false
                }
                ReaderPrefix::Quasiquote => {
                    quasi += 1;
                    false
                }
                ReaderPrefix::Unquote | ReaderPrefix::UnquoteSplicing if !hard && quasi > 0 => {
                    quasi -= 1;
                    quasi == 0
                }
                ReaderPrefix::ReadEval => {
                    hard = false;
                    quasi = 0;
                    true
                }
                _ => false,
            };
            prefixes.push(Prefix {
                view,
                spans,
                index,
                active,
            });
        }
        pending.extend(view.children.iter().map(|child| (child, hard, quasi)));
    }
    prefixes
}

struct MappedEdit {
    input: ByteSpan,
    output: Range<usize>,
    common_prefix: usize,
}

impl MappedEdit {
    const fn covers_output(&self, span: ByteSpan) -> bool {
        self.output.start <= span.start().get() && span.end().get() <= self.output.end
    }

    const fn touches_output(&self, span: ByteSpan) -> bool {
        span.start().get() < self.output.end && self.output.start < span.end().get()
    }
}

fn touches(span: ByteSpan, edit: ByteSpan) -> bool {
    if edit.is_empty() {
        span.contains(edit.start())
    } else {
        edit.start() < span.end() && span.start() < edit.end()
    }
}

fn mapped_boundary(edits: &[MappedEdit], offset: usize, after_insertion: bool) -> Option<usize> {
    let mut shift = 0_isize;
    for edit in edits {
        let start = edit.input.start().get();
        if offset < start || (offset == start && !after_insertion) {
            break;
        }
        if offset < edit.input.end().get() {
            return None;
        }
        shift += edit.output.len() as isize - edit.input.len() as isize;
    }
    offset.checked_add_signed(shift)
}

fn assign_prefix(
    old: usize,
    candidates: &[Vec<usize>],
    assigned: &mut [Option<usize>],
    seen: &mut HashSet<usize>,
) -> bool {
    for &new in &candidates[old] {
        if seen.insert(new)
            && assigned[new]
                .is_none_or(|previous| assign_prefix(previous, candidates, assigned, seen))
        {
            assigned[new] = Some(old);
            return true;
        }
    }
    false
}

fn prefix_matches(
    source: &str,
    fixed: &str,
    before: &[Prefix<'_>],
    after: &[Prefix<'_>],
    edits: &[MappedEdit],
) -> (HashSet<ByteSpan>, HashSet<ByteSpan>) {
    let owners: Vec<_> = before
        .iter()
        .map(|prefix| {
            edits
                .iter()
                .position(|edit| edit.input.contains_span(prefix.span()))
        })
        .collect();
    let after_at: BTreeMap<_, _> = after
        .iter()
        .map(|prefix| (prefix.span().start().get(), *prefix))
        .collect();
    let mut matched = HashSet::new();
    let mut missing_anchor = HashSet::new();
    let mut reserved = HashSet::new();
    // Positional matches have unique output tokens. Reserve them before looking
    // for copies so an identical moved operand cannot claim a retained escape.
    for (&prefix, owner) in before.iter().zip(&owners) {
        let operand = prefix.operand();
        let Some(owner) = owner else {
            let retained = mapped_boundary(edits, prefix.span().start().get(), true)
                .and_then(|start| after_at.get(&start))
                .filter(|after| prefix.same_token(**after, source, fixed));
            let Some(&retained) = retained else {
                missing_anchor.insert(prefix.span());
                continue;
            };
            reserved.insert(retained.span());
            let unchanged = prefix.same_operand(retained, source, fixed);
            let candidate_operand = retained.operand();
            let attached = mapped_boundary(edits, operand.end, false)
                == Some(candidate_operand.end)
                && (mapped_boundary(edits, operand.start, false) == Some(candidate_operand.start)
                    || (unchanged
                        && mapped_boundary(edits, operand.start, true)
                            == Some(candidate_operand.start)));
            if attached && (unchanged || (prefix.active && retained.active)) {
                matched.insert(prefix.span());
            }
            if !attached
                && (unchanged
                    || !edits.iter().any(|edit| {
                        !edit.input.is_empty()
                            && edit.input.start().get() < operand.end
                            && operand.start < edit.input.end().get()
                    }))
            {
                missing_anchor.insert(prefix.span());
            }
            continue;
        };
        let edit = &edits[*owner];
        if operand.end > edit.input.end().get() {
            // A prefix written by an edit may still read its untouched operand
            // past the replacement. Match the tail at its mapped end, never an
            // equal-looking operand supplied by a different edit.
            let input_end = edit.input.end().get();
            let Some(end) = mapped_boundary(edits, operand.end, false) else {
                continue;
            };
            let tail = source.get(input_end..operand.end) == fixed.get(edit.output.end..end);
            let operand_start = (operand.start >= input_end)
                .then(|| mapped_boundary(edits, operand.start, false))
                .flatten();
            if let Some((_, candidate)) =
                after_at.range(edit.output.clone()).find(|(_, candidate)| {
                    edit.covers_output(candidate.span())
                        && candidate.operand().end == end
                        && !reserved.contains(&candidate.span())
                        && ((tail && prefix.same_operand(**candidate, source, fixed))
                            || (prefix.active
                                && candidate.active
                                && operand_start == Some(candidate.operand().start)
                                && prefix.same_token(**candidate, source, fixed)))
                })
            {
                reserved.insert(candidate.span());
                matched.insert(prefix.span());
            }
        } else if operand.end <= edit.input.start().get() + edit.common_prefix {
            let start = edit.output.start + prefix.span().start().get() - edit.input.start().get();
            if let Some(&candidate) = after_at.get(&start) {
                if prefix.same_operand(candidate, source, fixed)
                    && candidate.operand().end
                        == edit.output.start + operand.end - edit.input.start().get()
                    && reserved.insert(candidate.span())
                {
                    matched.insert(prefix.span());
                }
            }
        }
    }

    // Exact pairs form an edit-local multiset. A covered token can also stay
    // on unchanged leading bytes while its compound operand is unwrapped.
    // Reassign matches when an unchanged-position candidate can satisfy both.
    let candidates: Vec<Vec<_>> = before
        .iter()
        .zip(&owners)
        .map(|(&prefix, &owner)| {
            let Some(edit) = owner.map(|owner| &edits[owner]) else {
                return Vec::new();
            };
            if matched.contains(&prefix.span()) || prefix.operand().end > edit.input.end().get() {
                return Vec::new();
            }
            let anchor = (prefix.active
                && prefix.operand().start <= edit.input.start().get() + edit.common_prefix)
                .then(|| {
                    edit.output.start + prefix.span().start().get() - edit.input.start().get()
                });
            after
                .iter()
                .enumerate()
                .filter_map(|(index, &candidate)| {
                    if !edit.covers_output(candidate.span())
                        || candidate.operand().end > edit.output.end
                        || reserved.contains(&candidate.span())
                    {
                        return None;
                    }
                    let exact = prefix.same_operand(candidate, source, fixed);
                    let unwrapped = anchor == Some(candidate.span().start().get())
                        && candidate.active
                        && prefix.same_token(candidate, source, fixed)
                        && prefix.view.reader_prefixes[prefix.index..]
                            == candidate.view.reader_prefixes[candidate.index..]
                        && views(prefix.view).iter().skip(1).any(|child| {
                            source[child.span.as_range()]
                                == fixed[candidate.view.content_span.as_range()]
                        });
                    (exact || unwrapped).then_some(index)
                })
                .collect()
        })
        .collect();
    let mut assigned = vec![None; after.len()];
    for old in 0..before.len() {
        assign_prefix(old, &candidates, &mut assigned, &mut HashSet::new());
    }
    matched.extend(assigned.into_iter().flatten().map(|old| before[old].span()));
    (matched, missing_anchor)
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
        output_edits.push(MappedEdit {
            input: *span,
            output: start..end,
            common_prefix: source[span.as_range()]
                .bytes()
                .zip(text.bytes())
                .take_while(|(before, after)| before == after)
                .count(),
        });
        delta += text.len() as isize - span.len() as isize;
    }
    let after_views = views(&after_root);
    let prefixes = reader_prefixes(&before, &before_root);
    let after_prefixes = reader_prefixes(&after, &after_root);
    let (matched, missing_anchor) =
        prefix_matches(source, fixed, &prefixes, &after_prefixes, &output_edits);
    let all_views = views(&before_root);
    let allowed_span = all_views
        .iter()
        .find(|view| {
            finding.contains_span(view.span)
                && edits.iter().any(|(edit, _)| touches(view.span, *edit))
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
            .filter(|(edit, _)| touches(view.span, *edit))
            .collect();
        let view_prefixes = prefixes
            .iter()
            .filter(|prefix| prefix.view.span == view.span);
        let active = view_prefixes.clone().filter(|prefix| prefix.active);
        if active
            .clone()
            .any(|prefix| !matched.contains(&prefix.span()))
        {
            return Err(format!("{rule} removed a code escape prefix"));
        }
        if view_prefixes
            .clone()
            .any(|prefix| missing_anchor.contains(&prefix.span()))
        {
            return Err(format!("{rule} removed a reader prefix"));
        }
        if relevant.is_empty() {
            continue;
        }
        if relevant.iter().all(|(edit, _)| {
            prefixes.iter().any(|prefix| {
                prefix.active
                    && prefix.view.span != view.span
                    && view.span.contains_span(prefix.view.span)
                    && prefix.view.span.contains_span(*edit)
            })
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
            // Lifting a prefixed form can append to the retained prefix stack.
            let retained = mapped_boundary(&output_edits, view.span.start().get(), true)
                .is_some_and(|start| {
                    after_views.iter().any(|node| {
                        node.span.start().get() == start
                            && node.reader_prefixes.starts_with(&view.reader_prefixes)
                    })
                });
            if !view_prefixes
                .clone()
                .all(|prefix| matched.contains(&prefix.span()))
                && !retained
            {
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
                    && output_edits.iter().any(|edit| {
                        edit.input == *span && fixed.get(edit.output.clone()) == Some(expected)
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
        if view_prefixes
            .clone()
            .all(|prefix| matched.contains(&prefix.span()))
        {
            continue;
        }
        let full = &source[view.span.as_range()];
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
        let replacements = output_edits
            .iter()
            .filter(|edit| touches(view.span, edit.input));
        let before_count = all_views
            .iter()
            .filter(|node| {
                node.kind != ExpressionKind::Root
                    && node.reader_prefixes.is_empty()
                    && &source[node.span.as_range()] == datum
                    && replacements
                        .clone()
                        .any(|edit| touches(node.span, edit.input))
            })
            .count();
        let mapped_start = mapped_boundary(&output_edits, view.content_span.start().get(), false);
        let mapped_end = mapped_boundary(&output_edits, view.content_span.end().get(), false);
        let local_datum = |node: &&ExpressionView| {
            node.kind != ExpressionKind::Root
                && &fixed[node.content_span.as_range()] == datum
                && (replacements
                    .clone()
                    .any(|edit| edit.touches_output(node.span))
                    || (mapped_start == Some(node.content_span.start().get())
                        && mapped_end == Some(node.content_span.end().get())))
        };
        let new: Vec<_> = after_views
            .iter()
            .copied()
            .filter(local_datum)
            .filter(|node| node.reader_prefixes.is_empty())
            .collect();
        if allowed_span == Some(view.span) && new.len() <= before_count {
            return Err(format!(
                "{rule} changed the content of its prefix-removal target {full:?}"
            ));
        }
        if allowed_span != Some(view.span) && !quoted_argument {
            for edit in replacements.clone() {
                let nonliteral = after_views.iter().any(|node| {
                    node.kind != ExpressionKind::Root
                        && node.reader_prefixes.is_empty()
                        && edit.covers_output(node.span)
                        && literal_value(dialect, node).is_none()
                });
                if nonliteral {
                    return Err(format!(
                        "{rule} replaced protected expression {full:?} with nonliteral text in {dialect:?}"
                    ));
                }
            }
        }
        let self_evaluating = view.kind == ExpressionKind::Atom
            && new
                .iter()
                .any(|node| literal_value(dialect, node).is_some());
        let allowed_quote = allowed_span == Some(view.span);
        let spans_edit_boundary = view_prefixes.clone().any(|prefix| {
            !matched.contains(&prefix.span())
                && replacements.clone().any(|edit| {
                    edit.input.contains_span(prefix.span())
                        && prefix.operand().end > edit.input.end().get()
                })
        });
        let substituted = after_views
            .iter()
            .copied()
            .any(|node| local_datum(&node) && !node.reader_prefixes.is_empty());
        // A bare datum introduced by another edit can expose a loss, but
        // only local evidence or a specific exception can prove preservation.
        let bare_datum_count = |views: &[&ExpressionView], text: &str| {
            views
                .iter()
                .filter(|node| {
                    node.kind != ExpressionKind::Root
                        && node.reader_prefixes.is_empty()
                        && &text[node.span.as_range()] == datum
                        && (view.kind != ExpressionKind::Atom
                            || literal_value(dialect, node).is_none())
                })
                .count()
        };
        if !self_evaluating
            && !allowed_quote
            && !quoted_argument
            && (new.len() > before_count
                || spans_edit_boundary
                || substituted
                || bare_datum_count(&after_views, fixed) > bare_datum_count(&all_views, source))
        {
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
    let quoted_vector = "`(+ #(a))";
    let edit = ByteSpan::new(ByteOffset::new(1), ByteOffset::new(quoted_vector.len()));
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            quoted_vector,
            "`(a)",
            "single-operand-arithmetic",
            span(quoted_vector.len()),
            &[(edit, "(a)".to_owned())]
        )
        .is_err()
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
    assert!(
        !reader_prefixes(&hard, &hard.root_view())
            .iter()
            .any(|prefix| prefix.active)
    );
    assert_eq!(
        reader_prefixes(&quasi, &quasi.root_view())
            .iter()
            .filter(|prefix| prefix.active)
            .count(),
        1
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
fn prefix_controls_preserve_an_untouched_escape_when_its_parent_is_lifted() {
    use paredit_core_syntax::sexpr::ByteOffset;

    let span = |start, end| ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end));
    assert!(
        check_preservation(
            Dialect::CommonLisp,
            "`(f ,x)",
            "`,x",
            "any",
            span(0, 7),
            &[(span(1, 4), String::new()), (span(6, 7), String::new())],
        )
        .is_ok()
    );
}

#[test]
fn prefix_controls_reject_lost_or_inactive_code_escapes() {
    use paredit_core_syntax::sexpr::ByteOffset;

    for (source, fixed, start, end, replacement) in [
        ("`(+ (,@xs))", "`(xs)", 1, 11, "(xs)"),
        ("`(+ (#.(f)))", "`((f))", 1, 12, "((f))"),
        ("`(,x ,x)", "`(,x)", 2, 5, ""),
        ("`(f ,x ,x)", "`(,x)", 1, 10, "(,x)"),
        ("`(f ,x)", "`(`(,x))", 1, 7, "(`(,x))"),
        ("`(,x)", "`(`,x)", 1, 2, "(`"),
        ("`(f ,x)", "`(,a\\,x)", 1, 7, "(,a\\,x)"),
    ] {
        let edit = ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end));
        assert_eq!(
            format!("{}{replacement}{}", &source[..start], &source[end..]),
            fixed
        );
        assert_eq!(
            check_preservation(
                Dialect::CommonLisp,
                source,
                fixed,
                "any",
                edit,
                &[(edit, replacement.to_owned())],
            ),
            Err("any removed a code escape prefix".to_owned()),
            "{source:?} -> {fixed:?}"
        );
    }
}

#[test]
fn prefix_controls_reject_reusing_a_prefix_suffix() {
    use paredit_core_syntax::sexpr::ByteOffset;

    for (source, fixed, start, end, replacement, lost) in [
        ("`(`(f ,,x ,x))", "`(`,,x x)", 3, 13, ",,x x", ",x"),
        ("(f ''x 'x)", "(f ''x x)", 0, 10, "(f ''x x)", "'x"),
    ] {
        let edit = ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end));
        assert_eq!(
            format!("{}{replacement}{}", &source[..start], &source[end..]),
            fixed
        );
        assert_eq!(
            check_preservation(
                Dialect::CommonLisp,
                source,
                fixed,
                "any",
                edit,
                &[(edit, replacement.to_owned())],
            ),
            Err(format!(
                "any replaced protected expression {lost:?} with nonliteral text in CommonLisp"
            ))
        );
    }
}

fn assert_review_edit(
    source: &str,
    fixed: &str,
    rule: &str,
    replacements: &[(usize, usize, &str)],
    preserves: bool,
) {
    use paredit_core_syntax::sexpr::ByteOffset;

    let edits: Vec<_> = replacements
        .iter()
        .map(|&(start, end, text)| {
            (
                ByteSpan::new(ByteOffset::new(start), ByteOffset::new(end)),
                text.to_owned(),
            )
        })
        .collect();
    let mut applied = source.to_owned();
    for (span, text) in edits.iter().rev() {
        applied.replace_range(span.as_range(), text);
    }
    assert_eq!(applied, fixed);
    SyntaxTree::parse_with_dialect(source, Dialect::CommonLisp).expect("valid source");
    SyntaxTree::parse_with_dialect(fixed, Dialect::CommonLisp).expect("valid replacement");
    let finding = ByteSpan::new(ByteOffset::new(0), ByteOffset::new(source.len()));
    let outcome = check_preservation(Dialect::CommonLisp, source, fixed, rule, finding, &edits);
    assert_eq!(
        outcome.is_ok(),
        preserves,
        "{source:?} -> {fixed:?}: {outcome:?}"
    );
}

#[test]
fn prefix_review_rejects_misattached_escape() {
    assert_review_edit(
        "`(progn ,a)",
        "`(other ,'b a)",
        "redundant-progn",
        &[(1, 11, "(other ,'b a)")],
        false,
    );
}

#[test]
fn prefix_review_rejects_reusing_a_prefix_from_another_edit() {
    assert_review_edit(
        "(when (not (f 'a ''a)) x)",
        "(unless ''a (f a ''a) x)",
        "negated-when-unless",
        &[(1, 5, "unless ''a"), (6, 22, "(f a ''a)")],
        false,
    );
    assert_review_edit(
        "(f 'a ''a) x",
        "(f a ''a) ''a",
        "any",
        &[(3, 9, "a ''a"), (11, 12, "''a")],
        false,
    );
}

#[test]
fn prefix_review_preserves_anchored_escapes_before_matching_copies() {
    assert_review_edit(
        "`(f ,a ,(or a))",
        "`(f ,a ,a)",
        "any",
        &[(1, 15, "(f ,a ,a)")],
        true,
    );
}

#[test]
fn prefix_review_preserves_exact_swaps_when_a_body_rewrite_is_also_possible() {
    let source = "`(f ,(or a) ,a)";
    assert_review_edit(
        source,
        "`(f ,a ,(or a))",
        "any",
        &[(1, source.len(), "(f ,a ,(or a))")],
        true,
    );
}

#[test]
fn prefix_review_checks_operands_across_edit_boundaries() {
    for (source, fixed, replacements) in [
        ("`(a)", "` (a)", &[(0, 2, "` (")][..]),
        ("`(f ,a)", "`,a", &[(1, 5, ","), (6, 7, "")][..]),
        ("`(f , a)", "`,a", &[(1, 6, ","), (7, 8, "")][..]),
        (
            "`(f ,(or a))",
            "`,a",
            &[(1, 5, ","), (5, 11, "a"), (11, 12, "")][..],
        ),
    ] {
        assert_review_edit(source, fixed, "any", replacements, true);
    }
    for (source, fixed, replacements) in [
        ("`(f ,a)", "`(,b a)", &[(1, 5, "(,b ")][..]),
        ("`(, a)", "`(, a a)", &[(4, 4, "a ")][..]),
        ("('a)", "(\\'a)", &[(1, 1, "\\")][..]),
        ("(' a)", "(' a a)", &[(3, 3, "a ")][..]),
        ("('a)", "(#'a)", &[(1, 3, "#'a")][..]),
        ("(f 'a) x", "(f a) 'a", &[(3, 5, "a"), (7, 8, "'a")][..]),
        ("('foo o)", "(foo)", &[(1, 6, "fo")][..]),
        ("(f 'a) x", "(f ) a", &[(3, 5, ""), (7, 8, "a")][..]),
    ] {
        assert_review_edit(source, fixed, "any", replacements, false);
    }
    let source = "(typep x 'string)";
    assert_review_edit(
        source,
        "(stringp y) 'string",
        "typep-predicate",
        &[(0, source.len(), "(stringp y) 'string")],
        false,
    );
}

#[test]
fn prefix_review_checks_real_unwrap_fixes() {
    for (dialect, source, rule, expected, mutation) in [
        (
            Dialect::CommonLisp,
            "`(and (,a))",
            "single-operand-boolean",
            "`(,a)",
            Some("(,@a)"),
        ),
        (
            Dialect::CommonLisp,
            "`(and (,@a))",
            "single-operand-boolean",
            "`(,@a)",
            Some("(,.a)"),
        ),
        (
            Dialect::CommonLisp,
            "`(progn (,a))",
            "redundant-progn",
            "`(,a)",
            None,
        ),
        (
            Dialect::CommonLisp,
            "`(progn (#.'a))",
            "redundant-progn",
            "`(#.'a)",
            Some("(#.a)"),
        ),
        (
            Dialect::CommonLisp,
            "`(progn ,a)",
            "redundant-progn",
            "`,a",
            None,
        ),
        (
            Dialect::CommonLisp,
            "`((progn ,a) y)",
            "redundant-progn",
            "`(,a y)",
            None,
        ),
        (
            Dialect::CommonLisp,
            "(when (not (f 'a ''a)) x)",
            "negated-when-unless",
            "(unless (f 'a ''a) x)",
            None,
        ),
        (
            Dialect::Scheme,
            "(begin 'a)",
            "scheme-begin-single-form",
            "'a",
            Some("a"),
        ),
        (
            Dialect::Racket,
            "(begin0 'a)",
            "racket-begin0-single-form",
            "'a",
            Some("a"),
        ),
    ] {
        let (finding, fix) = run_catalog_fixed(CATALOG, head_index(), dialect, source)
            .into_iter()
            .find(|(finding, _)| finding.rule == rule)
            .expect("target rule has a finding");
        let (edits, fixed) = fix.expect("target rule has a fix");
        assert_eq!(fixed, expected);
        assert!(
            check_preservation(dialect, source, &fixed, rule, finding.span, &edits)
                .unwrap_or_else(|error| panic!("{source:?} -> {fixed:?}: {error}"))
                > 0
        );

        if let Some(mutation) = mutation {
            let [(span, _)] = edits.as_slice() else {
                panic!("expected a single edit")
            };
            let mut bad = source.to_owned();
            bad.replace_range(span.as_range(), mutation);
            SyntaxTree::parse_with_dialect(&bad, dialect).expect("valid mutation");
            assert!(
                check_preservation(
                    dialect,
                    source,
                    &bad,
                    rule,
                    finding.span,
                    &[(*span, mutation.to_owned())]
                )
                .is_err(),
                "{source:?} -> {bad:?}"
            );
        }
    }
}

#[test]
fn single_operand_arithmetic_preserves_moved_reader_prefixes() {
    use paredit_core_syntax::sexpr::ByteOffset;

    for (source, expected) in [
        ("`(+\n  (,a)\n)", "`(,a)"),
        ("`(+(,a))", "`(,a)"),
        ("`(+ ,a)", "`,a"),
        ("`(\n+\n#(a)\n\n)", "`#(a)"),
    ] {
        let (finding, fix) = run_catalog_fixed(CATALOG, head_index(), Dialect::CommonLisp, source)
            .into_iter()
            .find(|(finding, _)| finding.rule == "single-operand-arithmetic")
            .expect("single-operand-arithmetic finding");
        let (edits, fixed) = fix.expect("single-operand-arithmetic fix");
        assert_eq!(finding.span.as_range(), 0..source.len());
        assert_eq!(
            edits,
            vec![(
                ByteSpan::new(ByteOffset::new(1), finding.span.end()),
                expected[1..].to_owned(),
            )]
        );
        assert_eq!(fixed, expected);
        let checked = check_preservation(
            Dialect::CommonLisp,
            source,
            &fixed,
            finding.rule,
            finding.span,
            &edits,
        )
        .unwrap_or_else(|error| panic!("{source:?} -> {fixed:?}, {edits:?}: {error}"));
        assert!(checked > 0);
    }
}

#[test]
fn prefix_preservation() {
    check_source(Dialect::CommonLisp, "(,(+ ; note\n a))\n")
        .expect("commented arithmetic preserves the unquote prefix");
    check_source(Dialect::CommonLisp, "`(a ,(typep x 'string))")
        .expect("typep fix preserves the unquote prefix");
    super::support::run_property_prefix(
        "proptest-regressions/lint_prefix_properties.txt",
        check_source,
    );
}

#[test]
fn format_newline_fix_preserves_the_quasiquote_prefix() {
    let source = "`(format t \"~%\")";
    let (finding, fix) = run_catalog_fixed(CATALOG, head_index(), Dialect::CommonLisp, source)
        .into_iter()
        .find(|(finding, _)| finding.rule == "format-newline")
        .expect("format-newline finding");
    let (edits, fixed) = fix.expect("format-newline fix");
    assert_eq!(fixed, "`(terpri)");
    check_preservation(
        Dialect::CommonLisp,
        source,
        &fixed,
        finding.rule,
        finding.span,
        &edits,
    )
    .expect("format-newline fix preserves the quasiquote prefix");
}
