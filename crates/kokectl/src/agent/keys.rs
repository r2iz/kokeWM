// SPDX-License-Identifier: GPL-3.0-or-later
//! The names `agent chord` takes for Linux key codes. They name places on a US keyboard, not
//! the characters of the user's layout.

/// Keys whose codes follow each other, from the first one's.
const ROWS: [(u32, &str); 6] = [
    (2, "1 2 3 4 5 6 7 8 9 0 minus equal backspace tab"),
    (16, "q w e r t y u i o p leftbrace rightbrace enter ctrl"),
    (
        30,
        "a s d f g h j k l semicolon apostrophe grave shift backslash",
    ),
    (44, "z x c v b n m comma dot slash rightshift"),
    (59, "f1 f2 f3 f4 f5 f6 f7 f8 f9 f10"),
    (
        102,
        "home up pageup left right end down pagedown insert delete",
    ),
];
const OTHERS: [(&str, u32); 8] = [
    ("esc", 1),
    ("alt", 56),
    ("space", 57),
    ("f11", 87),
    ("f12", 88),
    ("rightctrl", 97),
    ("rightalt", 100),
    ("super", 125),
];

/// The codes of `chord`: names, or `code:N`, joined by `+`.
pub(crate) fn chord(chord: &str) -> Option<Vec<u32>> {
    chord.split('+').map(code).collect()
}

fn code(name: &str) -> Option<u32> {
    if let Some(code) = name.strip_prefix("code:") {
        return code.parse().ok().filter(|&code| code != 0);
    }
    let in_rows = ROWS.iter().find_map(|(first, row)| {
        let at = row.split(' ').position(|key| key == name)?;
        Some(first + u32::try_from(at).ok()?)
    });
    in_rows.or_else(|| OTHERS.iter().find(|(key, _)| *key == name).map(|(_, c)| *c))
}

#[cfg(test)]
mod tests {
    use super::chord;

    #[test]
    fn names_and_codes_make_a_chord_and_anything_else_none() {
        for (text, codes) in [
            ("ctrl+l", &[29, 38][..]),
            ("ctrl+shift+t", &[29, 42, 20]),
            ("alt+f4", &[56, 62]),
            ("1+0+tab", &[2, 11, 15]),
            ("enter", &[28]),
            ("backslash+m+rightshift", &[43, 50, 54]),
            ("f10+pagedown+delete", &[68, 109, 111]),
            ("super+code:240", &[125, 240]),
        ] {
            assert_eq!(chord(text).as_deref(), Some(codes), "{text}");
        }
        for text in ["", "ctrl+", "Ctrl+l", "38x", "code:0", "code:-1", "あ"] {
            assert_eq!(chord(text), None, "{text}");
        }
    }
}
