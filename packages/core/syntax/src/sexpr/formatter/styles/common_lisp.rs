use super::{Formatter, ListStyle};
use crate::common_lisp::normalize_common_lisp_operator_head;
use crate::dialect::Dialect;
use crate::sexpr::tree::{NodeKind, SyntaxTree};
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
        _ => None,
    }
}

impl Formatter {
    pub(in crate::sexpr::formatter) fn arg_columns(
        &self,
        tree: &SyntaxTree,
        node_id: NodeId,
    ) -> ArgColumns {
        if self.dialect != Dialect::CommonLisp {
            return ArgColumns::Default;
        }
        self.head_text(tree, node_id)
            .map_or(ArgColumns::Default, |head| {
                arg_columns_for_head(
                    &normalize_common_lisp_operator_head(head).to_ascii_lowercase(),
                )
            })
    }
}
