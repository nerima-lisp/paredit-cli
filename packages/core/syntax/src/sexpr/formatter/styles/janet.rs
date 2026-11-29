use super::{Formatter, ListStyle};

impl Formatter {
    pub(super) fn janet_style_for_head(head: &str) -> ListStyle {
        if head == "case" {
            return ListStyle::CaseClauses;
        }
        Self::janet_indent_spec(head).map_or_else(
            || Self::common_lisp_style_for_head(head),
            |(args, offset)| {
                Self::distinguished_body_with_compact(
                    args,
                    offset,
                    Self::common_lisp_style_for_head(head).can_compact(),
                )
            },
        )
    }

    pub(super) fn janet_indent_spec(head: &str) -> Option<(usize, usize)> {
        match head {
            "and" | "cond" | "do" | "or" | "reduce" | "try" => Some((0, 2)),
            "case" | "if" | "if-let" | "if-not" | "let" | "loop" | "match" | "unless" | "when"
            | "when-let" | "while" => Some((1, 4)),
            "each" => Some((2, 4)),
            "for" => Some((3, 4)),
            "fn" | "varfn" => Some((1, 2)),
            _ if head.starts_with("def") || head.starts_with("with-") => Some((1, 2)),
            _ => None,
        }
    }
}
