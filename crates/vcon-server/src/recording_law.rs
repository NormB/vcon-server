// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! The notice on recording law that `serve` logs when it starts.
//!
//! Recording conversations and keeping them is regulated, and whoever runs
//! the server is responsible for determining that what it stores is lawful.
//! The site says so on every page. The server says so where its operator
//! reads: one `WARN` line on standard error at each start, after the
//! `serving` line, that names the page listing the rules.
//!
//! `recording_law.acknowledged = true` in the configuration ends the line.
//! The setting records that the operator has read the notice. It changes
//! nothing else the server does, and it makes no recording lawful: the
//! line says so itself.
//!
//! The line is logged from this module, so its target is
//! `vcon_server::recording_law` and a reader of the lines of
//! `vcon_server::serve` sees the same lines as before.

/// The page that lists the rules by jurisdiction, with their sources.
pub const PAGE: &str = "https://vcon-server.com/docs/recording-law/";

/// The configuration key that ends the warning.
pub const KEY: &str = "recording_law.acknowledged";

/// What the warning says: who is responsible, where the rules are listed,
/// which setting ends it, and what that setting does not do.
const NOTICE: &str = "recording conversations and keeping them is regulated: you are \
    responsible for determining that storing yours is lawful where you and each party are; \
    see https://vcon-server.com/docs/recording-law/ (not legal advice); to end this warning \
    set recording_law.acknowledged = true in the configuration, which records that you have \
    read it and does not make a recording lawful";

/// What `vcon-server serve --help` says after its options: the same, in
/// lines no longer than a terminal's 80 columns.
pub const HELP: &str = "\
Recording conversations and keeping them is regulated. You are responsible for
determining that storing yours is lawful where you and each party are:
https://vcon-server.com/docs/recording-law/ (not legal advice). The server logs
this as a warning at each start until the configuration sets
recording_law.acknowledged = true, which records that you have read it and does
not make a recording lawful.";

/// The warning a start logs: `None` once the configuration acknowledges
/// it (`acknowledged`, the key [`KEY`]).
#[must_use]
pub fn notice(acknowledged: bool) -> Option<&'static str> {
    (!acknowledged).then_some(NOTICE)
}

/// Logs [`notice`] at `WARN`, once: `serve` calls it after its `serving`
/// line and before any background job starts.
pub(crate) fn warn_at_start(acknowledged: bool) {
    if let Some(text) = notice(acknowledged) {
        tracing::warn!("{text}");
    }
}

#[cfg(test)]
mod tests {
    use super::{HELP, KEY, NOTICE, PAGE, notice};

    #[test]
    fn success_a_start_that_has_not_acknowledged_it_is_warned() {
        let text = notice(false).expect("not acknowledged: a warning");
        for words in [
            "is regulated",
            "you are responsible for determining",
            "not legal advice",
            "does not make a recording lawful",
        ] {
            assert!(text.contains(words), "the warning says {words:?}: {text}");
        }
    }

    #[test]
    fn success_the_warning_names_the_page_and_the_key_that_ends_it() {
        assert!(NOTICE.contains(PAGE), "the page's address: {NOTICE}");
        assert!(
            NOTICE.contains(&format!("{KEY} = true")),
            "the setting, as the file writes it: {NOTICE}"
        );
    }

    #[test]
    fn success_the_warning_is_one_line() {
        assert!(!NOTICE.contains('\n'), "one log line: {NOTICE:?}");
        assert!(!NOTICE.contains("  "), "no run of spaces: {NOTICE:?}");
    }

    #[test]
    fn success_the_help_says_the_same_in_lines_a_terminal_holds() {
        for words in [
            "is regulated",
            "You are responsible for\ndetermining",
            PAGE,
            "not legal advice",
            "recording_law.acknowledged = true",
            "not make a recording lawful",
        ] {
            assert!(HELP.contains(words), "the help says {words:?}: {HELP}");
        }
        for line in HELP.lines() {
            assert!(line.len() <= 80, "a line of {} columns: {line}", line.len());
        }
    }

    #[test]
    fn failure_an_acknowledged_start_is_not_warned() {
        assert_eq!(notice(true), None, "acknowledged: no warning");
    }
}
