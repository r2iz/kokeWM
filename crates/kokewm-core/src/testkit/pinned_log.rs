// SPDX-License-Identifier: GPL-3.0-or-later
//! The lines of kokewm.log that S11's report reads, pinned (`tests/fixtures/s11-log.txt`; the
//! audit before S11, as J-2218 and J-3256 pinned S9's and S10's): each writer's test asserts
//! that it writes exactly its pinned line, and the e2e's `tty_report::names` finds in the same
//! file each message and field the report reads, so a writer and its reader cannot drift apart
//! unseen.

use super::log_capture::LoggedEvent;

/// The pinned lines of S11's writers.
pub(crate) const S11_LOG: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/s11-log.txt"
));

/// The pinned line that says `message`, after its time: `LEVEL target: message key=value…`.
fn pinned(message: &str) -> Option<&'static str> {
    S11_LOG
        .lines()
        .filter_map(|line| Some(line.split_once(' ')?.1.trim_start()))
        .find(|rest| {
            rest.split_once(": ").is_some_and(|(_, said)| {
                said == message || said.starts_with(&format!("{message} "))
            })
        })
}

/// Asserts that `event` is written as the line [`S11_LOG`] pins for its message: its level,
/// target, message and fields in order, each value as kokewm's log format writes it, but those
/// of the fields named in `varying` (a pid, a process's name), whose pinned values are the
/// fixture's own.
///
/// # Panics
/// If no line is pinned for its message, or the pinned one differs (the message names what
/// it writes, to pin it).
pub(crate) fn assert_pinned(event: &LoggedEvent, varying: &[&str]) {
    let written = event.as_written();
    let Some(pinned) = pinned(&event.message) else {
        panic!(
            "no line of {:?} in tests/fixtures/s11-log.txt; it writes:\n{written}",
            event.message
        );
    };
    let mut expected = format!("{} {}: {}", event.level, event.target, event.message);
    let mut rest = pinned.strip_prefix(expected.as_str()).unwrap_or("");
    let fields: Vec<(&str, &str)> = event.written_fields().collect();
    for (n, (key, value)) in fields.iter().enumerate() {
        let start = format!(" {key}=");
        let pinned_value = rest.strip_prefix(start.as_str()).map(|after| {
            let end = fields
                .get(n + 1)
                .and_then(|(next, _)| after.find(&format!(" {next}=")))
                .unwrap_or(after.len());
            let (value, more) = after.split_at(end);
            rest = more;
            value
        });
        let value = match pinned_value {
            Some(pinned) if varying.contains(key) => pinned,
            _ => value,
        };
        expected += &format!("{start}{value}");
    }
    assert_eq!(
        expected, pinned,
        "the writer and tests/fixtures/s11-log.txt differ (change both, and tty_report::s11); \
         it writes:\n{written}"
    );
}

#[cfg(test)]
mod tests {
    use super::{S11_LOG, pinned};

    /// Every pinned line is kokewm's (target `kokewm_core::…`) and its message is pinned once.
    #[test]
    fn each_message_is_pinned_once() {
        let mut messages = Vec::new();
        for line in S11_LOG.lines() {
            let rest = line
                .split_once(' ')
                .map(|(_, r)| r.trim_start())
                .unwrap_or("");
            let (head, said) = rest.split_once(": ").expect("LEVEL target: message");
            assert!(
                head.split_once(' ')
                    .is_some_and(|(_, t)| t.starts_with("kokewm_core::"))
            );
            let message = said
                .split(' ')
                .take_while(|w| !w.contains('='))
                .collect::<Vec<_>>();
            messages.push(message.join(" "));
        }
        for message in &messages {
            assert_eq!(
                messages.iter().filter(|m| *m == message).count(),
                1,
                "{message}"
            );
            assert!(pinned(message).is_some(), "{message}");
        }
    }
}
