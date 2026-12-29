// SPDX-License-Identifier: GPL-3.0-or-later
//! Text that applications and devices gave kokeWM, as it can be shown on a terminal.

use std::fmt::Write as _;

/// `text` as a TOML basic string.
pub(super) fn toml_string(text: &str) -> String {
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", printable(&escaped))
}

/// `text`, which kokeWM did not write, with what does not print (controls, and the marks that turn the
/// direction of what follows) escaped as TOML does.
pub(super) fn printable(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let prints = matches!(c, '"' | '\'' | '\\') || c.escape_debug().len() == 1;
        let _ = match (prints, u32::from(c)) {
            (true, _) => write!(out, "{c}"),
            (false, code @ 0..=0xffff) => write!(out, "\\u{code:04x}"),
            (false, code) => write!(out, "\\U{code:08x}"),
        };
    }
    out
}
