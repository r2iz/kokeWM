// SPDX-License-Identifier: GPL-3.0-or-later
//! Asking the policy host to rebuild windows' decorations (m6-plan 3.59, 4.3a the rebuild,
//! 4.11; ADR-031 decision 32): what a slot's `rebuild_on` reads cannot be evaluated ahead,
//! so kokeWM tells the host its values (`Event.ui_state`) and the host answers with the
//! window's diff.
//!
//! | Rule | |
//! |---|---|
//! | when | a window takes a slot whose `rebuild_on` names anything, its inputs' values change, or the slot is declared anew |
//! | in flight | one notice a window and slot; values that change before its answer are told once after it, the latest only |
//! | a loop | at most [`MAX_NOTICES_PER_LOOP`] notices; the rest wait for the next loop, in order |
//! | the end of a notice | its answer (the window's patch of its `rebuild_id`; applied or refused alike), [`ANSWER_WAIT`] without one, a new declaration of its slot (its answer would be stale) or the host's going; an answer of another id ends nothing |
//! | the host's going | every notice ends, nothing is told until the next host declares; then every window is told again |
//!
//! The title and the app id are not in a notice (the host reads them in the world, which the
//! app sends first); a change of either is a change of the inputs all the same. Each notice
//! names what it tells anew ([`NoticeCause`]: kokewm's log, which S11's report reads).

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use koke_policy::contract::UiSlotId;
use koke_time::MonoTime;

use crate::wm::WindowId;

/// The most notices a loop sends (m6-plan 4.11).
pub(crate) const MAX_NOTICES_PER_LOOP: usize = 64;
/// How long a notice waits for its answer (m6-plan 4.3a; inferred).
pub(crate) const ANSWER_WAIT: Duration = Duration::from_secs(1);

/// Where notices go: the policy host (`State::tell_ui_state`).
pub(crate) trait Notices {
    /// Tells the host that `window`'s decoration of `slot` needs a rebuild for `atoms`, the
    /// values of the slot's rebuild atoms, for `cause`; the notice's id, or `None` when it was
    /// not told (the slot is not declared).
    fn tell(
        &mut self,
        slot: UiSlotId,
        window: WindowId,
        atoms: Vec<bool>,
        cause: NoticeCause,
    ) -> Option<u32>;
}

/// What a notice tells the host anew.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum NoticeCause {
    /// The host was not told the window's values of the slot's revision: the window took
    /// the slot, the slot was declared anew, or a host came after one that went.
    First,
    /// Which of the values told before changed: its atoms, its title, its app id.
    Changed {
        atoms: bool,
        title: bool,
        app_id: bool,
    },
}

impl NoticeCause {
    /// What `latest` tells anew after `told` (`None`: never told).
    fn of(told: Option<&RebuildValues>, latest: &RebuildValues) -> Self {
        match told {
            None => Self::First,
            Some(told) => Self::Changed {
                atoms: told.atoms != latest.atoms,
                title: told.title != latest.title,
                app_id: told.app_id != latest.app_id,
            },
        }
    }
}

impl std::fmt::Display for NoticeCause {
    /// `first`, or what changed joined by `+` (`atoms+title`).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::First => f.write_str("first"),
            Self::Changed {
                atoms,
                title,
                app_id,
            } => {
                let names: Vec<&str> = [(atoms, "atoms"), (title, "title"), (app_id, "app_id")]
                    .into_iter()
                    .filter_map(|(changed, name)| changed.then_some(name))
                    .collect();
                f.write_str(&names.join("+"))
            }
        }
    }
}

/// The values of a slot's rebuild inputs for a window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RebuildValues {
    /// The values of the slot's rebuild atoms, in order.
    pub(crate) atoms: Vec<bool>,
    /// The title, if the slot reads it.
    pub(crate) title: Option<String>,
    /// The app id, if the slot reads it.
    pub(crate) app_id: Option<String>,
}

type Key = (UiSlotId, WindowId);

#[derive(Clone, Debug)]
struct Flight {
    revision: u32,
    latest: RebuildValues,
    /// The values of the last notice (in flight or ended); none: never told this host.
    told: Option<RebuildValues>,
    in_flight: Option<(u32, MonoTime)>,
    queued: bool,
}

/// The notices of every window and slot (the table of [`self`](crate::app::ui::rebuild)).
#[derive(Clone, Debug, Default)]
pub(crate) struct Rebuilds {
    flights: BTreeMap<Key, Flight>,
    queue: VecDeque<Key>,
    host_gone: bool,
}

impl Rebuilds {
    /// `window` draws `slot` (declared at `revision`), whose rebuild inputs have `values`
    /// now: it is told unless the host was told these values already.
    pub(crate) fn want(
        &mut self,
        slot: UiSlotId,
        window: WindowId,
        revision: u32,
        values: RebuildValues,
    ) {
        let key = (slot, window);
        let flight = self.flights.entry(key).or_insert_with(|| Flight {
            revision,
            latest: values.clone(),
            told: None,
            in_flight: None,
            queued: false,
        });
        if flight.revision != revision {
            // A notice of the old declaration has no answer to wait for: its patch is stale.
            flight.revision = revision;
            flight.told = None;
            flight.in_flight = None;
        }
        flight.latest = values;
        if flight.told.as_ref() != Some(&flight.latest) && !flight.queued {
            flight.queued = true;
            self.queue.push_back(key);
        }
    }

    /// Sends the notices that wait, at most [`MAX_NOTICES_PER_LOOP`], skipping those whose
    /// window and slot has one in flight (told after its answer); how many were sent.
    #[cfg(test)]
    pub(crate) fn flush(&mut self, now: MonoTime, notices: &mut dyn Notices) -> usize {
        self.flush_ready(now, notices, &|_| true)
    }

    /// [`Self::flush`] of the windows `ready` holds of (the policy sees them); the others'
    /// wait, in order.
    pub(crate) fn flush_ready(
        &mut self,
        now: MonoTime,
        notices: &mut dyn Notices,
        ready: &dyn Fn(WindowId) -> bool,
    ) -> usize {
        if self.host_gone {
            return 0;
        }
        let mut sent = 0;
        let mut held = VecDeque::new();
        while sent < MAX_NOTICES_PER_LOOP {
            let Some(key) = self.queue.pop_front() else {
                break;
            };
            let Some(flight) = self.flights.get_mut(&key) else {
                continue;
            };
            if flight.in_flight.is_some() || !ready(key.1) {
                held.push_back(key);
                continue;
            }
            flight.queued = false;
            if flight.told.as_ref() == Some(&flight.latest) {
                continue;
            }
            let (slot, window) = key;
            let cause = NoticeCause::of(flight.told.as_ref(), &flight.latest);
            let id = notices.tell(slot, window, flight.latest.atoms.clone(), cause);
            sent += 1;
            flight.told = Some(flight.latest.clone());
            if let Some(id) = id {
                let deadline = now.checked_add(ANSWER_WAIT).unwrap_or(now);
                flight.in_flight = Some((id, deadline));
            }
        }
        held.extend(self.queue.drain(..));
        self.queue = held;
        sent
    }

    /// The host answered `window`'s notice `rebuild_id` of `slot` (its patch applied or
    /// refused); whether that ended the notice in flight.
    pub(crate) fn answered(&mut self, slot: UiSlotId, window: WindowId, rebuild_id: u32) -> bool {
        let key = (slot, window);
        let Some(flight) = self.flights.get_mut(&key) else {
            return false;
        };
        if flight.in_flight.is_none_or(|(id, _)| id != rebuild_id) {
            return false;
        }
        flight.in_flight = None;
        Self::again(&mut self.queue, key, flight);
        true
    }

    /// The notices whose answer is past [`ANSWER_WAIT`] at `now` end; the windows and slots
    /// whose notice ended.
    pub(crate) fn due(&mut self, now: MonoTime) -> Vec<(UiSlotId, WindowId)> {
        let mut ended = Vec::new();
        for (key, flight) in &mut self.flights {
            if flight
                .in_flight
                .is_some_and(|(_, deadline)| deadline <= now)
            {
                flight.in_flight = None;
                Self::again(&mut self.queue, *key, flight);
                ended.push(*key);
            }
        }
        ended
    }

    /// A notice ended: told again if its values changed since.
    fn again(queue: &mut VecDeque<Key>, key: Key, flight: &mut Flight) {
        if flight.told.as_ref() != Some(&flight.latest) && !flight.queued {
            flight.queued = true;
            queue.push_back(key);
        }
    }

    /// The host went: every notice ends, and nothing is told until the next host declares.
    pub(crate) fn host_gone(&mut self) {
        self.host_gone = true;
        self.queue.clear();
        for flight in self.flights.values_mut() {
            flight.in_flight = None;
            flight.told = None;
            flight.queued = false;
        }
    }

    /// A host declared its UI: after a host's going, every window is told again.
    pub(crate) fn host_declared(&mut self) {
        if !std::mem::replace(&mut self.host_gone, false) {
            return;
        }
        for (key, flight) in &mut self.flights {
            if !flight.queued {
                flight.queued = true;
                self.queue.push_back(*key);
            }
        }
    }

    /// `window` no longer draws `slot` (another slot, its unmap, the slot forgotten).
    pub(crate) fn forget(&mut self, slot: UiSlotId, window: WindowId) {
        self.flights.remove(&(slot, window));
        self.queue.retain(|key| *key != (slot, window));
    }

    /// Every slot `window` drew is forgotten.
    pub(crate) fn forget_window(&mut self, window: WindowId) {
        self.flights.retain(|(_, w), _| *w != window);
        self.queue.retain(|(_, w)| *w != window);
    }

    /// The notice in flight of `window` and `slot`, if any.
    #[cfg(test)]
    pub(crate) fn in_flight(&self, slot: UiSlotId, window: WindowId) -> Option<u32> {
        self.flights
            .get(&(slot, window))
            .and_then(|f| f.in_flight)
            .map(|(id, _)| id)
    }

    /// When the next notice's answer is due.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.flights
            .values()
            .filter_map(|f| f.in_flight.map(|(_, deadline)| deadline))
            .min()
    }

    /// Whether notices wait to be sent.
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> bool {
        self.waiting_ready(&|_| true)
    }

    /// Whether notices of the windows `ready` holds of wait to be sent.
    pub(crate) fn waiting_ready(&self, ready: &dyn Fn(WindowId) -> bool) -> bool {
        !self.host_gone && self.queue.iter().any(|(_, w)| ready(*w))
    }
}

#[cfg(test)]
mod tests;
