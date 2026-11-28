//! Proptest strategies shared across the workspace's property tests.

use proptest::prelude::*;

/// Symbols that stand for special forms or literals in the generated documents.
///
/// A generated name that collides with one of these changes how the document
/// reads, so property tests that build calls or bindings from random symbols
/// exclude them by default.
pub const DEFAULT_RESERVED_SYMBOLS: &[&str] =
    &["defun", "false", "fn", "lambda", "let", "nil", "t", "true"];

const SYMBOL_PATTERN: &str = "[a-z][a-z0-9-]{0,8}";

/// A short lowercase symbol that is not in [`DEFAULT_RESERVED_SYMBOLS`].
pub fn symbol_strategy() -> impl Strategy<Value = String> {
    symbol_strategy_excluding(DEFAULT_RESERVED_SYMBOLS)
}

/// A short lowercase symbol that is not in `reserved`.
///
/// For tests whose set of special names differs from
/// [`DEFAULT_RESERVED_SYMBOLS`], such as package-definition keywords.
pub fn symbol_strategy_excluding(
    reserved: &'static [&'static str],
) -> impl Strategy<Value = String> {
    SYMBOL_PATTERN.prop_filter("symbol is not a reserved name", move |symbol| {
        !reserved.contains(&symbol.as_str())
    })
}

/// A short lowercase symbol with no reserved-name filtering.
pub fn symbol_strategy_unfiltered() -> impl Strategy<Value = String> {
    SYMBOL_PATTERN
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches_pattern(symbol: &str) -> bool {
        let mut bytes = symbol.bytes();
        bytes.next().is_some_and(|b| b.is_ascii_lowercase())
            && symbol.len() <= 9
            && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }

    proptest! {
        #[test]
        fn symbol_strategy_is_never_reserved_and_matches_pattern(symbol in symbol_strategy()) {
            prop_assert!(!DEFAULT_RESERVED_SYMBOLS.contains(&symbol.as_str()));
            prop_assert!(matches_pattern(&symbol), "unexpected symbol shape: {symbol:?}");
        }

        #[test]
        fn symbol_strategy_excluding_honours_its_own_list(
            symbol in symbol_strategy_excluding(&["a", "b", "c"]),
        ) {
            prop_assert!(!["a", "b", "c"].contains(&symbol.as_str()));
        }
    }
}
