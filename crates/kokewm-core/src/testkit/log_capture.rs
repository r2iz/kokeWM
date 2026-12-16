// SPDX-License-Identifier: GPL-3.0-or-later
//! Records the tracing events emitted on the current thread, for tests of what kokeWM logs:
//! as events ([`capture`]), or as the text kokewm's log format writes ([`written`]).
//!
//! The first capture installs a global subscriber that hands each event to the capture of
//! the thread that emitted it, if any. A scoped subscriber per test would not do: while it
//! is the only one, tracing caches a callsite's interest from the thread that first reaches
//! it, so a test thread without a capture could silence the callsite for every other one.
//! [`written`]'s scoped subscriber is therefore never the only one: it installs the global
//! one first too.

use std::cell::RefCell;
use std::sync::{Arc, Mutex, Once};
use std::{fmt, io};

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::layer::SubscriberExt as _;

/// An event recorded by [`capture`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LoggedEvent {
    pub(crate) level: Level,
    /// Its target (the module that logged it, unless it named another).
    pub(crate) target: String,
    pub(crate) message: String,
    /// The other fields in order, formatted with `Debug` (`%` fields with `Display`).
    pub(crate) fields: Vec<(&'static str, String)>,
    /// The values of `fields` as kokewm's log format writes them (a string quoted, as its
    /// `Debug`).
    written: Vec<String>,
}

impl LoggedEvent {
    /// The formatted value of the field `name`.
    pub(crate) fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(field, _)| *field == name)
            .map(|(_, value)| value.as_str())
    }

    /// The line kokewm's log format writes of it after the time: `LEVEL target: message
    /// key=value…` (`testkit::pinned_log` compares it with the pinned lines).
    pub(crate) fn as_written(&self) -> String {
        let mut line = format!("{} {}: {}", self.level, self.target, self.message);
        for ((key, _), value) in self.fields.iter().zip(&self.written) {
            line += &format!(" {key}={value}");
        }
        line
    }

    /// Its fields' names and their values as kokewm's log format writes them, in order.
    pub(crate) fn written_fields(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.fields
            .iter()
            .zip(&self.written)
            .map(|((key, _), value)| (*key, value.as_str()))
    }
}

/// The events recorded by [`capture`], in order.
#[derive(Debug, Default)]
pub(crate) struct CapturedLog(Vec<LoggedEvent>);

impl CapturedLog {
    /// The events logged with `message`.
    pub(crate) fn lines(&self, message: &str) -> Vec<&LoggedEvent> {
        self.0.iter().filter(|e| e.message == message).collect()
    }

    /// The events logged at `level` or a more severe one.
    pub(crate) fn at_or_above(&self, level: Level) -> Vec<&LoggedEvent> {
        // tracing orders the more verbose levels as the greater ones.
        self.0.iter().filter(|e| e.level <= level).collect()
    }
}

thread_local! {
    /// The events of the capture running on this thread, if one is.
    static CAPTURED: RefCell<Option<Vec<LoggedEvent>>> = const { RefCell::new(None) };
}

/// Runs `f` and returns what it logged on this thread, at every level.
///
/// # Panics
/// If another global tracing subscriber is set, or captures are nested.
pub(crate) fn capture<R>(f: impl FnOnce() -> R) -> (R, CapturedLog) {
    install_router();
    CAPTURED.with_borrow_mut(|captured| {
        assert!(captured.is_none(), "captures do not nest");
        *captured = Some(Vec::new());
    });
    let result = f();
    let events = CAPTURED.with_borrow_mut(Option::take).unwrap_or_default();
    (result, CapturedLog(events))
}

/// Installs the global [`ThreadRouter`] once, before any capture's subscriber: its interest
/// in every callsite keeps a callsite another thread reaches first from being silenced for
/// the captures (a scoped subscriber alone races with that thread's registration).
fn install_router() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        tracing::subscriber::set_global_default(ThreadRouter)
            .expect("no other global subscriber in the test binary");
    });
}

/// Runs `f` and returns the text that kokewm's log format writes for what it logged on this
/// thread, at every level: tracing-subscriber's default format, the one kokewm's main.rs
/// installs (its own test pins that), without colors, as the scripts run kokewm
/// (`NO_COLOR=1`).
///
/// # Panics
/// If another global tracing subscriber is set.
pub(crate) fn written<R>(f: impl FnOnce() -> R) -> (R, String) {
    install_router();
    let text = Arc::new(Mutex::new(Vec::new()));
    let format = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer({
            let text = Arc::clone(&text);
            move || Appender(Arc::clone(&text))
        });
    let result = tracing::subscriber::with_default(tracing_subscriber::registry().with(format), f);
    let text = text.lock().expect("the written text").clone();
    (result, String::from_utf8(text).expect("UTF-8"))
}

/// Appends what the log format writes to the text of [`written`].
struct Appender(Arc<Mutex<Vec<u8>>>);

impl io::Write for Appender {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .expect("the written text")
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Hands every event to the capture of the emitting thread; drops it without one.
struct ThreadRouter;

impl Subscriber for ThreadRouter {
    fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
        Interest::always()
    }

    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::TRACE)
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        CAPTURED.with_borrow_mut(|captured| {
            let Some(events) = captured else {
                return;
            };
            let mut visitor = FieldVisitor::default();
            event.record(&mut visitor);
            events.push(LoggedEvent {
                level: *event.metadata().level(),
                target: event.metadata().target().to_owned(),
                message: visitor.message,
                fields: visitor.fields,
                written: visitor.written,
            });
        });
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

#[derive(Default)]
struct FieldVisitor {
    message: String,
    fields: Vec<(&'static str, String)>,
    written: Vec<String>,
}

impl Visit for FieldVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            let value = format!("{value:?}");
            self.written.push(value.clone());
            self.fields.push((field.name(), value));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_owned();
        } else {
            self.written.push(format!("{value:?}"));
            self.fields.push((field.name(), value.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use tracing::Level;

    use super::{capture, written};

    #[test]
    fn the_events_at_or_above_a_level_are_those_at_it_and_the_more_severe_ones() {
        let ((), log) = capture(|| {
            tracing::info!("info");
            tracing::warn!("warn");
            tracing::error!("error");
        });

        let messages: Vec<_> = log
            .at_or_above(Level::WARN)
            .iter()
            .map(|e| e.message.as_str())
            .collect();
        assert_eq!(messages, ["warn", "error"]);
    }

    /// A captured event's written form is the line kokewm's log format writes of it after the
    /// time: a string quoted, a `%` field by its `Display`, a `?` one by its `Debug`.
    #[test]
    fn an_events_written_form_is_the_log_formats_line() {
        let say = || {
            tracing::info!(
                text = "a \"b\"",
                shown = %"x y",
                debug = ?Some(1),
                n = 3u32,
                on = true,
                "a line"
            );
        };
        let ((), log) = capture(say);
        let ((), text) = written(say);
        let line = text.lines().next().expect("a line");
        let after_time = line.split_once(' ').expect("a time").1.trim_start();
        assert_eq!(log.lines("a line")[0].as_written(), after_time);
    }
}
