use super::{Formatter, ListStyle};
use crate::common_lisp::{
    CommonLispLambdaListShape, CommonLispOperator, normalize_common_lisp_operator_head,
};
use crate::dialect::Dialect;
use crate::sexpr::formatter::lists::Arrangement;
use crate::sexpr::tree::{NodeKind, ReaderPrefix, SyntaxTree};
use crate::sexpr::types::NodeId;

/// Where Emacs `cl-indent.el` puts the arguments of a form that start a line
/// of their own, when that is not the generic body column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::sexpr::formatter) enum ArgColumns {
    /// The style's own columns apply.
    Default,
    /// Column offsets from the opening delimiter for the first arguments, in
    /// order: the integers of a `(6 4 &body)`-style spec. Later arguments
    /// keep the style's body column.
    Leading(&'static [usize]),
    /// `lisp-indent-tagbody`: a line starting with a symbol is a tag, one
    /// column in; any other statement sits `statement_offset` columns in.
    Tagbody { statement_offset: usize },
}

impl ArgColumns {
    /// The column for the argument at `position` (the head is 0) when it
    /// starts a line, or `None` to use the style's own column.
    pub(in crate::sexpr::formatter) fn column(
        self,
        tree: &SyntaxTree,
        child: NodeId,
        position: usize,
        base_column: usize,
    ) -> Option<usize> {
        match self {
            Self::Default => None,
            Self::Leading(offsets) => offsets
                .get(position - 1)
                .map(|offset| base_column.saturating_add(*offset)),
            Self::Tagbody { statement_offset } => {
                let node = tree.node(child);
                let text = node.span.slice(&tree.source);
                let is_tag = node.kind == NodeKind::Atom
                    && !text.starts_with(['"', '#', '\'', '`', ',', '|']);
                Some(base_column.saturating_add(if is_tag { 1 } else { statement_offset }))
            }
        }
    }
}

/// The `cl-indent.el` specs this formatter reproduces as columns. The
/// `(put 'name 'common-lisp-indent-function ...)` list near the end of that
/// file is the source; `def*` heads without a spec of their own use the
/// `(4 &lambda &body)` fallback in `common-lisp-indent-function-1`.
fn arg_columns_for_head(head: &str) -> ArgColumns {
    match head {
        // (1)
        "prog1" | "locally" => ArgColumns::Leading(&[4]),
        // (2)
        "prog2" => ArgColumns::Leading(&[4, 4]),
        // (5 &body)
        "unwind-protect" => ArgColumns::Leading(&[5]),
        // ((&whole 6 &rest 1) 4 &body)
        "with-slots" | "with-accessors" => ArgColumns::Leading(&[6, 4]),
        // (6 4 ...) through `define-condition . defclass`
        "define-condition" => ArgColumns::Leading(&[6, 4]),
        // (4 &lambda 4 &body)
        "defsetf" => ArgColumns::Leading(&[4, 4, 4]),
        // `def*` fallback, (4 &lambda &body)
        "define-symbol-macro" => ArgColumns::Leading(&[4, 4]),
        // lisp-indent-tagbody with the default `lisp-tag-body-indentation` 3
        "tagbody" | "prog" | "prog*" => ArgColumns::Tagbody {
            statement_offset: 3,
        },
        // lisp-indent-do hands the body to lisp-indent-tagbody with
        // `lisp-body-indent`
        "do" | "do*" => ArgColumns::Tagbody {
            statement_offset: 2,
        },
        _ => ArgColumns::Default,
    }
}

/// `common-lisp-indent-function-1` retries a symbol it does not know with the
/// text after the first package marker, `asdf:defsystem` as `defsystem`.
fn without_package_prefix(name: &str) -> &str {
    name.match_indices(':')
        .find(|(index, _)| {
            name[index + 1..]
                .chars()
                .next()
                .is_some_and(|next| next != ':')
        })
        .map_or(name, |(index, _)| &name[index + 1..])
}

/// Styles for Common Lisp heads that differ from the table shared with the
/// dialects that fall back to it.
pub(super) fn style(head: &str) -> Option<ListStyle> {
    let normalized = normalize_common_lisp_operator_head(head).to_ascii_lowercase();
    match normalized.as_str() {
        // `common-lisp-loop-part-indentation` puts every clause of an extended
        // `loop` at `lisp-loop-keyword-indentation`; it has no notion of a
        // conditional clause nesting its actions.
        "loop" => Some(ListStyle::Loop {
            continuation_offset: 6,
            indent_nested: false,
        }),
        // (2): the first argument is a body form, later ones align under it.
        "with-standard-io-syntax" => Some(Formatter::distinguished_body_with_compact(0, 2, false)),
        // ((&whole 4 1 &rest 1) &body)
        "print-unreadable-object" => Some(ListStyle::OneArgumentBody),
        // (0)
        "return" => Some(Formatter::distinguished_body(0, 2)),
        // (4 2)
        "defpackage" => Some(Formatter::distinguished_body(1, 4)),
        // (:method (&lambda &body)) in `defgeneric`
        ":method" => Some(Formatter::distinguished_body(1, 4)),
        // Without a spec, `common-lisp-indent-function-1` indents a `def*`
        // head as `(4 &lambda &body)`, and a `with-`, `without-` or `do-`
        // head as `(&lambda &body)`. It looks at the name without the package
        // prefix, so `:default-initargs` counts as a `def*` head.
        _ if Formatter::common_lisp_style_for_head(head) == ListStyle::General => {
            let name = without_package_prefix(&normalized);
            if name.starts_with("def") {
                Some(Formatter::distinguished_body(2, 4))
            } else if ["with-", "without-", "do-"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
            {
                Some(Formatter::distinguished_body(1, 4))
            } else {
                None
            }
        }
        _ => None,
    }
}

impl Formatter {
    pub(in crate::sexpr::formatter) fn arg_columns(
        &self,
        tree: &SyntaxTree,
        node_id: NodeId,
    ) -> ArgColumns {
        let Some(head) = self.head_text(tree, node_id) else {
            return ArgColumns::Default;
        };
        match self.dialect {
            Dialect::CommonLisp => arg_columns_for_head(
                &normalize_common_lisp_operator_head(head).to_ascii_lowercase(),
            ),
            Dialect::Lfe => super::lfe::arg_columns(head),
            _ => ArgColumns::Default,
        }
    }

    /// The child of a definition form that `lisp-indent-lambda-list` indents.
    pub(in crate::sexpr::formatter) fn lambda_list_position(
        &self,
        tree: &SyntaxTree,
        node_id: NodeId,
    ) -> Option<usize> {
        if self.dialect != Dialect::CommonLisp {
            return None;
        }
        let operator = CommonLispOperator::from_head(self.head_text(tree, node_id)?)?;
        // Neither has a spec in `cl-indent.el`, so its lambda list is plain data.
        if matches!(
            operator,
            CommonLispOperator::DefineCompilerMacro | CommonLispOperator::DefineMethodCombination
        ) {
            return None;
        }
        // `deftype` has the `(4 &lambda &body)` spec of `defun`.
        if operator == CommonLispOperator::Deftype {
            return Some(2);
        }
        let shape = operator.definition_lambda_list_shape()?;
        match shape {
            CommonLispLambdaListShape::ChildAt(position) => Some(position),
            CommonLispLambdaListShape::FirstListAtOrAfter(start) => tree
                .node(node_id)
                .children
                .iter()
                .enumerate()
                .skip(start)
                .find(|(_, child)| tree.node(**child).kind == NodeKind::List)
                .map(|(position, _)| position),
        }
    }

    /// `lisp-indent-lambda-list-keywords-regexp`.
    pub(in crate::sexpr::formatter) fn is_lambda_list_keyword(
        &self,
        tree: &SyntaxTree,
        node_id: NodeId,
    ) -> bool {
        self.atom_text(tree, node_id).is_some_and(|text| {
            matches!(
                text.to_ascii_lowercase().as_str(),
                "&optional"
                    | "&rest"
                    | "&key"
                    | "&allow-other-keys"
                    | "&aux"
                    | "&whole"
                    | "&body"
                    | "&environment"
            )
        })
    }

    /// Whether `common-lisp-indent-function-1` treats the list as quoted
    /// data. A list written `'(...)` is, and so is one nested in it within
    /// `lisp-indent-maximum-backtracking` levels unless a form between them
    /// has an indentation spec of its own. Its arguments then all indent one
    /// column past the opening parenthesis.
    pub(in crate::sexpr::formatter) fn in_quoted_data(
        &self,
        tree: &SyntaxTree,
        node_id: NodeId,
    ) -> bool {
        if self.dialect != Dialect::CommonLisp {
            return false;
        }
        let mut current = Some(node_id);
        for _ in 0..3 {
            let Some(id) = current else {
                return false;
            };
            let node = tree.node(id);
            if node.kind != NodeKind::List {
                return false;
            }
            if node.reader_prefixes().last() == Some(&ReaderPrefix::Quote) {
                return true;
            }
            if self
                .head_text(tree, id)
                .is_some_and(|head| self.style_for_head(head) != ListStyle::General)
            {
                return false;
            }
            current = node.parent;
        }
        false
    }

    /// How `child`, the first argument of `node_id`, lays out when it is a
    /// list that `cl-indent.el` gives a spec of its own: the lambda list of
    /// `lambda` and `:method`, the spec of `dolist` and `dotimes`, the name and
    /// options of `defstruct`.
    pub(in crate::sexpr::formatter) fn spec_list_arrangement(
        &self,
        tree: &SyntaxTree,
        node_id: NodeId,
        child: NodeId,
    ) -> Option<Arrangement> {
        let spec = tree.node(child);
        if self.dialect != Dialect::CommonLisp
            || spec.kind != NodeKind::List
            || spec.children.is_empty()
            || Self::carries_reader_prefix(spec)
        {
            return None;
        }
        let head = self.head_text(tree, node_id)?;
        // `(:method (&lambda &body))` of `defgeneric`.
        if head.eq_ignore_ascii_case(":method") {
            return Some(Arrangement::LambdaList);
        }
        match CommonLispOperator::from_head(head)? {
            CommonLispOperator::Dolist | CommonLispOperator::Dotimes => {
                Some(Arrangement::IterationSpec)
            }
            CommonLispOperator::Defstruct => Some(Arrangement::StructureOptions),
            CommonLispOperator::Lambda => Some(Arrangement::LambdaList),
            _ => None,
        }
    }
}
