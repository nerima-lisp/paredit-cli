use std::fmt::{self, Display, Write};

pub const fn terminal_safe<T: Display>(value: T) -> TerminalSafe<T> {
    TerminalSafe(value)
}

// Public since the extraction: this was crate-internal, a visibility that
// cannot cross a crate boundary, so the lint applies to it for the first time.
#[derive(Debug)]
pub struct TerminalSafe<T>(T);

impl<T: Display> Display for TerminalSafe<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(TerminalEscapeWriter(formatter), "{}", self.0)
    }
}

/// Renders an error's whole `source()` chain, escaped for a terminal.
///
/// Takes `&dyn Error` rather than a concrete type: the boundary renders a
/// [`crate::CommandFailure`], the budget check renders an
/// [`crate::ArgumentError`], and a feature is free to render its own. It used
/// to take `&anyhow::Error`, which meant every caller had to reach `anyhow`
/// just to print.
#[must_use]
pub const fn terminal_safe_error_chain(
    error: &dyn std::error::Error,
) -> TerminalSafeErrorChain<'_> {
    TerminalSafeErrorChain(error)
}

// Public since the extraction: this was crate-internal, a visibility that
// cannot cross a crate boundary, so the lint applies to it for the first time.
pub struct TerminalSafeErrorChain<'a>(&'a dyn std::error::Error);

impl Display for TerminalSafeErrorChain<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `error_chain` is what `{:#}` was: `thiserror`'s own `Display` stops
        // at the outermost message.
        write!(
            TerminalEscapeWriter(formatter),
            "{}",
            crate::error::error_chain(self.0)
        )
    }
}

impl fmt::Debug for TerminalSafeErrorChain<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("TerminalSafeErrorChain")
            .field(&self.0)
            .finish()
    }
}

struct TerminalEscapeWriter<'a, 'b>(&'a mut fmt::Formatter<'b>);

impl Write for TerminalEscapeWriter<'_, '_> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        for character in value.chars() {
            if is_terminal_control(character) {
                write!(self.0, "\\u{{{:x}}}", u32::from(character))?;
            } else {
                self.0.write_char(character)?;
            }
        }
        Ok(())
    }
}

const fn is_terminal_control(character: char) -> bool {
    matches!(
        character,
        '\u{0}'..='\u{1f}'
            | '\u{7f}'..='\u{9f}'
            | '\u{61c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}
