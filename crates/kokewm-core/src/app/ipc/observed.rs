// SPDX-License-Identifier: GPL-3.0-or-later
//! What the subscribers hear of (m6-plan 3 の 42, 4.7): the state of the kinds of events
//! observed at one loop iteration ([`Observed`]), and the events from one observation to the
//! next ([`changes`]).
//!
//! A kind observed at only one of the two tells nothing: a kind starts to be observed when its
//! first subscriber comes, which a snapshot tells of. Each kind's events come in the order of
//! [`EventKind::ALL`]:
//!
//! - an output that went is `output_removed` (in the order before), then each output that is
//!   new or changed in any field is `output_changed` with its whole state (in the order now),
//!   by connector name;
//! - a toplevel that went is `toplevel_removed` (in the order before), then each toplevel now
//!   (in its order) is `toplevel_added` if it is new, or `toplevel_changed` with the fields
//!   that changed, by identifier;
//! - the focus, the groups, the captures and the policy host are one event each when any of
//!   their fields changed;
//! - the configuration is one event at each load, even one with the same result;
//! - each heavy effect whose state changed is one `effect` (by name), then the outputs' blur,
//!   when any output's changed or an output's came or went, is one `blur` with every output's
//!   (ADR-031 decision 40).

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use koke_ipc::event::{Event, EventKind, Snapshot, ToplevelChange};

/// The state of the kinds of events observed at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Observed {
    /// The state; a kind not observed is `None`.
    pub(crate) snapshot: Snapshot,
    /// How many times the configuration was loaded by then (with `snapshot.config`): a load
    /// with the same result as the one before is an event all the same.
    pub(crate) config_loads: u64,
}

/// The events from `before` to `now`, for the kinds observed at both (see the module).
pub(crate) fn changes(before: &Observed, now: &Observed) -> Vec<Event> {
    let mut events = Vec::new();
    let (was, is) = (&before.snapshot, &now.snapshot);
    if let (Some(was), Some(is)) = (&was.outputs, &is.outputs) {
        events.extend(
            was.iter()
                .filter(|old| !is.iter().any(|new| new.name == old.name))
                .map(|old| Event::OutputRemoved {
                    name: old.name.clone(),
                }),
        );
        events.extend(
            is.iter()
                .filter(|new| !was.contains(new))
                .map(|new| Event::OutputChanged(new.clone())),
        );
    }
    if let (Some(was), Some(is)) = (&was.toplevels, &is.toplevels) {
        let by_id: BTreeMap<&str, _> = was.iter().map(|t| (t.id.as_str(), t)).collect();
        events.extend(
            was.iter()
                .filter(|old| !is.iter().any(|new| new.id == old.id))
                .map(|old| Event::ToplevelRemoved { id: old.id.clone() }),
        );
        for new in is {
            let Some(old) = by_id.get(new.id.as_str()) else {
                events.push(Event::ToplevelAdded(new.clone()));
                continue;
            };
            let change = ToplevelChange {
                id: new.id.clone(),
                app_id: (old.app_id != new.app_id).then(|| new.app_id.clone()),
                output: (old.output != new.output).then(|| new.output.clone()),
                state: (old.state != new.state).then(|| new.state.clone()),
            };
            if change.app_id.is_some() || change.output.is_some() || change.state.is_some() {
                events.push(Event::ToplevelChanged(change));
            }
        }
    }
    if let (Some(was), Some(is)) = (&was.focus, &is.focus)
        && was != is
    {
        events.push(Event::Focus(is.clone()));
    }
    if let (Some(was), Some(is)) = (&was.groups, &is.groups)
        && was != is
    {
        events.push(Event::Groups(is.clone()));
    }
    if let (Some(was), Some(is)) = (&was.capture, &is.capture)
        && was != is
    {
        events.push(Event::Capture(is.clone()));
    }
    if let (Some(was), Some(is)) = (&was.policy, &is.policy)
        && was != is
    {
        events.push(Event::Policy(is.clone()));
    }
    if let (Some(was_config), Some(is_config)) = (&was.config, &is.config)
        && (before.config_loads != now.config_loads || was_config != is_config)
    {
        events.push(Event::Config(is_config.clone()));
    }
    if let (Some(was), Some(is)) = (&was.effects, &is.effects) {
        events.extend(
            is.iter()
                .filter(|new| !was.contains(new))
                .map(|new| Event::Effect(new.clone())),
        );
    }
    if let (Some(was), Some(is)) = (&was.blur, &is.blur)
        && was != is
    {
        events.push(Event::Blur {
            outputs: is.clone(),
        });
    }
    debug_assert!(
        events
            .windows(2)
            .all(|pair| kind_order(pair[0].kind()) <= kind_order(pair[1].kind())),
        "the events come in the order of the kinds"
    );
    events
}

/// Where `kind` is in [`EventKind::ALL`].
fn kind_order(kind: EventKind) -> usize {
    EventKind::ALL
        .iter()
        .position(|&k| k == kind)
        .expect("every kind is in ALL")
}
