// SPDX-License-Identifier: GPL-3.0-or-later
//! kokectl's man page (m6-plan I3), in roff, made from the command table: kokectl's tests
//! check that `data/man/kokectl.1` is this page (and write it with `KOKECTL_BLESS=1`).

#[cfg(test)]
mod tests;

use crate::table::{COMMANDS, Spec, Tail, Value, Word};

/// The page, as installed at `data/man/kokectl.1`.
pub(crate) fn page() -> String {
    let mut page = String::from(HEAD);
    for spec in COMMANDS {
        page += &format!(".TP\n{}\n{}\n", synopsis(spec), text(spec.about));
    }
    page += TAIL;
    page
}

const HEAD: &str = r#".\" SPDX-License-Identifier: GPL-3.0-or-later
.\" Made from kokectl's command table (crates/kokectl/src/table.rs); kokectl's tests check it,
.\" and KOKECTL_BLESS=1 cargo test -p kokectl writes it again.
.TH KOKECTL 1 "" "kokeWM" "kokeWM Manual"
.SH NAME
kokectl \- ask a running kokeWM to do one thing, or stream its events
.SH SYNOPSIS
.B kokectl
.I COMMAND
.RI [ ARGUMENTS ]
.SH DESCRIPTION
kokectl talks to the kokeWM of the session over its IPC socket, in JSON lines.
Each command is one request: kokectl sends it, waits up to 10 seconds for kokeWM to take
it and answer, and prints the answer for people.
.B events
instead streams kokeWM's events as JSON lines, without a timeout, until it is interrupted
or kokeWM ends the stream.
No command tells the titles of windows.
.SH COMMANDS
"#;

const TAIL: &str = r#".PP
.B \-\-save
also keeps the change in
.IR outputs.toml .
.SH EVENTS
The first line of
.B events
is a
.B sync
line: the state of the kinds subscribed to, with the
.B revision
it was made at.
Each change follows as a line of its own (such as
.BR toplevel_added ,
.B focus
or
.BR capture ).
A subscriber that did not read in time gets a
.B lagged
line with the number of changes it missed, then a
.B sync
line again.
Every line has
.BR seq ,
the number of the line in kokeWM's stream; a snapshot that kokeWM sends in chunks is
printed as one
.B sync
line with the
.B seq
of its last chunk.
kokeWM may add fields and events; a reader ignores those it does not know.
.SH ENVIRONMENT
.TP
.B KOKEWM_SOCKET
The path of kokeWM's IPC socket.
.TP
.BR XDG_RUNTIME_DIR ", " WAYLAND_DISPLAY
Without
.BR KOKEWM_SOCKET ,
kokectl finds kokeWM at
.IR $XDG_RUNTIME_DIR/kokewm\-$WAYLAND_DISPLAY.sock .
.SH EXIT STATUS
.TP
.B 0
Done.
.TP
.B 1
kokeWM refused the request (or the subscription) and said why,
or a window screenshot failed or could not be written.
.TP
.B 2
The arguments are no command.
.TP
.B 3
kokeWM cannot be reached: no socket, no answer, an answer kokectl does not understand, or
the end of an event stream.
.SH EXAMPLES
.EX
kokectl output DP\-2 hdr toggle
kokectl output test DP\-2=3840x2160@144,hdr DP\-4=off
kokectl events \-\-kind toplevels,focus
kokectl screenshot window \-\-focused \-o shot.png
grim \-T "$(kokectl debug toplevels \-\-focused)"
.EE
.SH FILES
The shells' completions:
.IR data/completions/kokectl.bash ,
.I data/completions/_kokectl
and
.I data/completions/kokectl.fish
of kokeWM's tree (also printed by
.BR "kokectl completions" ).
"#;

/// `spec`'s synopsis in roff: its words bold, its values italic.
fn synopsis(spec: &Spec) -> String {
    let bold = |word: &str| format!("\\fB{}\\fR", escape(word));
    let italic = |value: Value| format!("\\fI{}\\fR", escape(value.placeholder()));
    let mut parts: Vec<String> = spec
        .words
        .iter()
        .map(|word| match *word {
            Word::Literal(word) => bold(word),
            Word::OneOf(words) => words.iter().map(|w| bold(w)).collect::<Vec<_>>().join("|"),
            Word::Value(value) => italic(value),
        })
        .collect();
    match spec.tail {
        Tail::Nothing => {}
        Tail::Optional(value) => parts.push(format!("[{}]", italic(value))),
        Tail::Repeated(value) => parts.push(format!("[{} ...]", italic(value))),
    }
    for flag in spec.flags {
        let value = flag
            .value
            .map(|v| format!(" {}", italic(v)))
            .unwrap_or_default();
        let repeats = if flag.repeats { "..." } else { "" };
        parts.push(format!("[{}{value}]{repeats}", bold(flag.name)));
    }
    parts.join(" ")
}

/// `text` as a line of roff text.
fn text(text: &str) -> String {
    let text = escape(text);
    if text.starts_with(['.', '\'']) {
        format!("\\&{text}")
    } else {
        text
    }
}

/// `text` with roff's escapes: a backslash, and a hyphen as a minus (what is typed).
fn escape(text: &str) -> String {
    text.replace('\\', "\\e").replace('-', "\\-")
}
