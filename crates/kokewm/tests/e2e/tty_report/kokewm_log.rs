// SPDX-License-Identifier: GPL-3.0-or-later
//! kokewm's log as events: the lines of tracing's fmt layer without colors (`tty-run.sh`
//! sets `NO_COLOR`),
//! `<time> <LEVEL> [<span>{<fields>}:...: ]<target>: <message>[ <field>=<value>...]`.
//! The other lines (the continuation of a message, a client's output, a panic) hold no
//! event.

use std::fmt;

/// The level of an event.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        })
    }
}

/// One event of the log.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogEvent<'a> {
    /// When it was logged, as the fmt layer writes it: `2026-10-01T01:15:00.000001Z`.
    pub(crate) time: &'a str,
    pub(crate) level: Level,
    /// The module that logged it, such as `kokewm_core::app::stop`.
    pub(crate) target: &'a str,
    /// The message and its fields.
    pub(crate) text: &'a str,
    /// The whole line.
    pub(crate) line: &'a str,
}

impl<'a> LogEvent<'a> {
    /// Whether it was logged in `module` or in a module inside it.
    pub(crate) fn logged_in(&self, module: &str) -> bool {
        self.target
            .strip_prefix(module)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    }

    /// When it was logged, in microseconds since 1970 (UTC); `None` for a time the fmt layer
    /// does not write.
    pub(crate) fn micros(&self) -> Option<i64> {
        utc_micros(self.time)
    }

    /// Whether its message is `message`, alone or followed by fields.
    pub(crate) fn says(&self, message: &str) -> bool {
        self.text.strip_prefix(message).is_some_and(|rest| {
            let next_word = rest
                .strip_prefix(' ')
                .and_then(|fields| fields.split(' ').next());
            rest.is_empty() || next_word.is_some_and(is_field)
        })
    }

    /// The value of its field `key` as the log writes it: a quoted or bracketed value whole,
    /// with its quotes or brackets.
    pub(crate) fn field(&self, key: &str) -> Option<&'a str> {
        let mut rest = self.text;
        while !rest.is_empty() {
            let word_end = rest.find(' ').unwrap_or(rest.len());
            let (name, value) = match rest[..word_end].split_once('=') {
                Some((name, _)) => (name, &rest[name.len() + 1..]),
                None => ("", &rest[word_end..]),
            };
            let len = if name.is_empty() { 0 } else { value_len(value) };
            if name == key {
                return Some(&value[..len]);
            }
            rest = value[len..]
                .trim_start_matches(|c: char| c != ' ')
                .trim_start();
        }
        None
    }
}

/// A time as the fmt layer and `date -u +%Y-%m-%dT%H:%M:%S.%6NZ` write it, in microseconds
/// since 1970 (UTC); `None` for another form.
pub(crate) fn utc_micros(time: &str) -> Option<i64> {
    let (date, time) = time.strip_suffix('Z')?.split_once('T')?;
    let mut ymd = date.splitn(3, '-').map(str::parse::<i64>);
    let (Some(Ok(year)), Some(Ok(month)), Some(Ok(day))) = (ymd.next(), ymd.next(), ymd.next())
    else {
        return None;
    };
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut hms = clock.splitn(3, ':').map(str::parse::<i64>);
    let (Some(Ok(hour)), Some(Ok(minute)), Some(Ok(second))) = (hms.next(), hms.next(), hms.next())
    else {
        return None;
    };
    // The fraction's first six digits, padded: microseconds.
    let digits: String = fraction.chars().chain("000000".chars()).take(6).collect();
    let micros = digits.parse::<i64>().ok()?;
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    Some(seconds * 1_000_000 + micros)
}

/// The days from 1970-01-01 to the date `year`-`month`-`day` of the proleptic Gregorian
/// calendar (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Whether `word` starts a field, `<name>=`.
fn is_field(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The length of the field value at the start of `value`: to the closing quote of a quoted
/// value, the closing bracket of a bracketed one (a list), or the next space.
fn value_len(value: &str) -> usize {
    let closing = match value.chars().next() {
        Some('"') => None,
        Some('[') => Some(']'),
        _ => return value.find(' ').unwrap_or(value.len()),
    };
    let mut quoted = closing.is_none();
    let mut escaped = false;
    for (i, c) in value.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' if quoted && closing.is_none() => return i + 1,
            '"' => quoted = !quoted,
            c if !quoted && Some(c) == closing => return i + 1,
            _ => {}
        }
    }
    value.len()
}

/// The events of `log`, in order.
pub(crate) fn events(log: &str) -> Vec<LogEvent<'_>> {
    log.lines().filter_map(event).collect()
}

/// The event `line` holds, if it has a time and a level: at its start, or after a client's
/// output that did not end its line. Its target is empty if it cannot be read, so that no
/// WARN or ERROR escapes the allowlist.
fn event(line: &str) -> Option<LogEvent<'_>> {
    let (time, level, rest) = line
        .char_indices()
        .find_map(|(i, _)| level_after_time(&line[i..]))?;
    // A target without `::` (a crate's root, such as the bin's `kokewm`) reads like a span
    // without fields: without a target after it, it is the target.
    let (target, text) = after_spans(rest)
        .and_then(target_and_text)
        .or_else(|| target_and_text(rest))
        .unwrap_or(("", rest));
    Some(LogEvent {
        time,
        level,
        target,
        text,
        line,
    })
}

/// The time, the level and what follows them, if `text` starts with the fmt layer's time and
/// a level: `2026-10-01T01:15:00.000001Z  WARN ...`.
fn level_after_time(text: &str) -> Option<(&str, Level, &str)> {
    let bytes = text.as_bytes();
    let shaped = bytes.len() >= 20
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[10] == b'T';
    if !shaped {
        return None;
    }
    let (time, rest) = text.split_once(' ')?;
    if !time.ends_with('Z') {
        return None;
    }
    let rest = rest.trim_start();
    let (level, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let level = match level {
        "TRACE" => Level::Trace,
        "DEBUG" => Level::Debug,
        "INFO" => Level::Info,
        "WARN" => Level::Warn,
        "ERROR" => Level::Error,
        _ => return None,
    };
    Some((time, level, rest))
}

/// What follows the span scope at the start of `rest`, `name{fields}:name:...: `, if it
/// starts with one.
fn after_spans(rest: &str) -> Option<&str> {
    let mut rest = rest;
    loop {
        let name = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if name == 0 {
            return None;
        }
        rest = &rest[name..];
        if rest.starts_with('{') {
            rest = &rest[span_fields_len(rest)?..];
        }
        rest = rest.strip_prefix(':')?;
        if let Some(after) = rest.strip_prefix(' ') {
            return Some(after);
        }
    }
}

/// The length of the span fields `{...}` at the start of `rest`, whose quoted values may
/// hold braces.
fn span_fields_len(rest: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in rest.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The target and the text of `rest`, `<target>: <text>`.
fn target_and_text(rest: &str) -> Option<(&str, &str)> {
    let (target, text) = match rest.split_once(": ") {
        Some(split) => split,
        None => (rest.strip_suffix(':')?, ""),
    };
    let is_path = !target.is_empty()
        && target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':');
    is_path.then_some((target, text))
}

#[cfg(test)]
mod tests {
    use super::{Level, events};

    #[test]
    fn events_are_the_lines_with_a_time_and_a_level() {
        let log = "\
2026-10-01T01:15:00.000001Z  INFO kokewm: kokewm starting build=0123-4567-89ab
2026-10-01T01:15:00.100000Z  WARN smithay::backend::drm::device::fd: Unable to become drm \
master, assuming unprivileged mode
2026-10-01T01:15:20.000000Z ERROR kokewm_core::app::stop: census check failed
client buffers in flight: count 0 -> 2, bytes 0 -> 0
Selected WSI platform: wayland
thread 'main' panicked at crates/kokewm-core/src/app/tty.rs:1:1:
2026-10-01T01:15:20.100000Z DEBUG kokewm_core::output::drm: stale vblank
2026-10-01T01:15:20.200000Z TRACE kokewm_core::output::drm: flipped point=7
frame 3 at 2026-10-01T01:15:20.300000Z was late
";
        let events = events(log);
        let summary: Vec<(Level, &str, &str)> =
            events.iter().map(|e| (e.level, e.target, e.text)).collect();
        assert_eq!(
            summary,
            [
                (
                    Level::Info,
                    "kokewm",
                    "kokewm starting build=0123-4567-89ab"
                ),
                (
                    Level::Warn,
                    "smithay::backend::drm::device::fd",
                    "Unable to become drm master, assuming unprivileged mode"
                ),
                (
                    Level::Error,
                    "kokewm_core::app::stop",
                    "census check failed"
                ),
                (Level::Debug, "kokewm_core::output::drm", "stale vblank"),
                (Level::Trace, "kokewm_core::output::drm", "flipped point=7"),
            ]
        );
        assert_eq!(events[2].line, log.lines().nth(2).unwrap());
    }

    /// Every WARN and ERROR must reach the allowlist: an event whose target cannot be read
    /// keeps its text with an empty target, and an event that follows a client's output
    /// without a line end (the clients write to the same file) is still read.
    #[test]
    fn every_time_and_level_start_an_event() {
        let log = "\
2026-10-01T01:15:00.300000Z  INFO a line without a target
2026-10-01T01:15:00.400000Z  WARN a-span{n=1}: kokewm_core::app::tty: flip pending for 1 s
Selected WSI platform: wayland2026-10-01T01:15:01.000000Z ERROR kokewm_core::output::drm: \
a flip did not complete within 12 s
2026-10-01T01:15:02.000000Z ERROR
";
        let events = events(log);
        let summary: Vec<(Level, &str, &str)> =
            events.iter().map(|e| (e.level, e.target, e.text)).collect();
        assert_eq!(
            summary,
            [
                (Level::Info, "", "a line without a target"),
                (
                    Level::Warn,
                    "",
                    "a-span{n=1}: kokewm_core::app::tty: flip pending for 1 s"
                ),
                (
                    Level::Error,
                    "kokewm_core::output::drm",
                    "a flip did not complete within 12 s"
                ),
                (Level::Error, "", ""),
            ]
        );
        assert_eq!(
            events[2].line,
            log.lines().nth(2).unwrap(),
            "the whole line"
        );
    }

    /// Smithay logs inside spans, which the fmt layer writes before the target, with their
    /// fields in braces.
    #[test]
    fn the_target_follows_the_span_scope() {
        let log = "\
2026-10-01T01:15:00.000000Z  WARN backend_session{type=\"libseat\"}: \
smithay::backend::session::libseat: seat paused
2026-10-01T01:15:00.000000Z  INFO drm_atomic{crtc=crtc::Handle(151)}:drm_gbm: \
smithay::backend::drm::surface::gbm: a: b
2026-10-01T01:15:00.000000Z  INFO outer:inner{path=\"a}b: c\"}: kokewm_core::x: msg
2026-10-01T01:15:00.000000Z ERROR kokewm_core::output::drm: needs_sync: KMS cannot take \
the frame's fence as IN_FENCE_FD
2026-10-01T01:15:00.000000Z ERROR kokewm: kokewm failed: no seat
";
        let events = events(log);
        let summary: Vec<(&str, &str)> = events.iter().map(|e| (e.target, e.text)).collect();
        assert_eq!(
            summary,
            [
                ("smithay::backend::session::libseat", "seat paused"),
                ("smithay::backend::drm::surface::gbm", "a: b"),
                ("kokewm_core::x", "msg"),
                (
                    "kokewm_core::output::drm",
                    "needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD"
                ),
                ("kokewm", "kokewm failed: no seat"),
            ]
        );
    }

    /// The time of each event, as microseconds that subtract: across a second, a midnight
    /// and a month's end, and after a client's output on the same line.
    #[test]
    fn each_event_has_its_time() {
        let log = "\
2026-10-01T01:15:00.300000Z  INFO kokewm_core::app::tty: session paused n=1
2026-10-01T01:15:01.000000Z  INFO kokewm_core::app::tty: session activated n=1
2026-10-31T23:59:59.900000Z  INFO kokewm_core::app::tty: session paused n=2
Selected WSI platform: wayland2026-11-01T00:00:00.100000Z  INFO kokewm_core::app::tty: \
session activated n=2
";
        let events = events(log);
        let micros: Vec<i64> = events.iter().map(|e| e.micros().expect("a time")).collect();
        assert_eq!(micros[1] - micros[0], 700_000);
        assert_eq!(micros[3] - micros[2], 200_000);
        assert_eq!(micros[2] - micros[1], 2_673_898_900_000, "30 days later");
    }

    #[test]
    fn modules_messages_and_fields_are_read_as_the_log_writes_them() {
        let log = "\
2026-10-01T01:15:00.300000Z  INFO kokewm_core::output::drm::kms: scanout buffer fourcc=XR24 \
modifier=0x100000000000009 candidates=[\"0x0\", \"0x100000000000009\"] note=\"a b=c\" last=1
2026-10-01T01:15:20.000000Z  INFO kokewm_core::app::stop: exit status=0 gpu=idle census=ok \
validation_errors=0 clients_terminated=1
";
        let events = events(log);
        let scanout = &events[0];
        assert!(scanout.logged_in("kokewm_core::output::drm"));
        assert!(scanout.logged_in("kokewm_core::output::drm::kms"));
        assert!(scanout.logged_in("kokewm_core"));
        assert!(!scanout.logged_in("kokewm_core::output::dr"));
        assert!(!scanout.logged_in("kokewm"));
        assert!(scanout.says("scanout buffer"));
        assert!(!scanout.says("scanout"), "a message is matched whole");
        assert_eq!(scanout.field("fourcc"), Some("XR24"));
        assert_eq!(scanout.field("modifier"), Some("0x100000000000009"));
        assert_eq!(
            scanout.field("candidates"),
            Some("[\"0x0\", \"0x100000000000009\"]")
        );
        assert_eq!(scanout.field("note"), Some("\"a b=c\""));
        assert_eq!(scanout.field("last"), Some("1"));
        assert_eq!(scanout.field("b"), None, "a quoted value holds no field");
        assert_eq!(scanout.field("missing"), None);
        let exit = &events[1];
        assert!(exit.says("exit"));
        assert_eq!(exit.field("status"), Some("0"));
        assert_eq!(exit.field("clients_terminated"), Some("1"));
    }
}
