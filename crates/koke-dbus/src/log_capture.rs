// SPDX-License-Identifier: GPL-3.0-or-later
//! Records the tracing events emitted on the current thread, for the tests of what koke-dbus
//! logs (kokewm-core's testkit has its own; koke-dbus does not depend on it).
//!
//! The first capture installs a global subscriber that hands each event to the capture of
//! the thread that emitted it, if any: a scoped subscriber would race with the other test
//! threads over a callsite's cached interest.

use std::cell::RefCell;
use std::fmt;
use std::sync::Once;

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};

/// An event recorded by [`capture`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Logged {
    pub(crate) level: Level,
    pub(crate) message: String,
    /// The other fields in order: a string as it is, any other value by its `Debug`.
    pub(crate) fields: Vec<(&'static str, String)>,
    /// The values of `fields` as kokewm's log format writes them: a string quoted (its
    /// `Debug`), a `%` field by its `Display`, any other value by its `Debug`.
    written: Vec<String>,
}

impl Logged {
    /// The value of the field `name`.
    pub(crate) fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(field, _)| *field == name)
            .map(|(_, value)| value.as_str())
    }

    /// The value of the field `name` as kokewm's log format writes it.
    pub(crate) fn written(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .zip(&self.written)
            .find(|((field, _), _)| *field == name)
            .map(|(_, value)| value.as_str())
    }
}

thread_local! {
    static CAPTURED: RefCell<Option<Vec<Logged>>> = const { RefCell::new(None) };
}

/// Runs `f` and returns what it logged on this thread, at every level.
///
/// # Panics
/// If another global tracing subscriber is set, or captures are nested.
pub(crate) fn capture<R>(f: impl FnOnce() -> R) -> (R, Vec<Logged>) {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        tracing::subscriber::set_global_default(ThreadRouter)
            .expect("no other global subscriber in koke-dbus's tests");
    });
    CAPTURED.with_borrow_mut(|captured| {
        assert!(captured.is_none(), "captures do not nest");
        *captured = Some(Vec::new());
    });
    let result = f();
    let events = CAPTURED.with_borrow_mut(Option::take).unwrap_or_default();
    (result, events)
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
            let mut visitor = Fields::default();
            event.record(&mut visitor);
            events.push(Logged {
                level: *event.metadata().level(),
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
struct Fields {
    message: String,
    fields: Vec<(&'static str, String)>,
    written: Vec<String>,
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let value = format!("{value:?}");
        if field.name() == "message" {
            self.message = value;
        } else {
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
