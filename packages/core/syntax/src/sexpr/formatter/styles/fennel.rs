use super::{Formatter, ListStyle};

pub(super) fn indent_spec(head: &str) -> Option<(usize, usize)> {
    match head {
        "lambda" | "λ" | "fn" | "while" | "eval-compiler" | "macro" => Some((1, 2)),
        "do" => Some((0, 2)),
        "let" | "when" | "for" | "each" | "doto" | "match" | "match-try" | "case" | "case-try"
        | "with-open" | "collect" | "icollect" | "fcollect" | "accumulate" | "faccumulate" => {
            Some((1, 4))
        }
        _ if head.starts_with("def")
            || head.starts_with("with-")
            || head.contains(".def")
            || head.contains(".with-") =>
        {
            Some((1, 2))
        }
        _ => None,
    }
}

pub(super) fn style(head: &str) -> Option<ListStyle> {
    if head == "case" {
        return Some(ListStyle::CaseClauses);
    }
    if head == "do" {
        return Some(ListStyle::Do);
    }
    indent_spec(head).map(|(distinguished_args, first_arg_offset)| {
        Formatter::distinguished_body_with_compact(
            distinguished_args,
            first_arg_offset,
            Formatter::common_lisp_style_for_head(head).can_compact(),
        )
    })
}
