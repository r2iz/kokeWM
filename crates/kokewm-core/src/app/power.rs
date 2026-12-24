// SPDX-License-Identifier: GPL-3.0-or-later
//! The outputs' power as the app asks the backend for it (m2-plan 3.26, O5; m6-plan 3.24,
//! ADR-030 decision 24), and as wlr-output-power-management's clients see it.
//!
//! Each ask says why ([`PowerAsk`]): the built-in DPMS timeout (`[power] dpms_timeout`, a
//! watcher of `app::idle`) asks every output off for the idleness, the user's input lets on
//! again the outputs the timeout put off (`[power] wake_on_input`), logind's sleep
//! (`app::sleep`) asks the outputs that are on off before the machine sleeps and lets them
//! on after the wake (the input's wake is held back in between), and an output-power client
//! asks off or on in so many words, as kokectl's `output … power` does (which reaches the
//! loop data directly: `IpcTarget::power_outputs`). Input and those asks also let on what a
//! sleep holds off should logind never tell of its wake. The loop takes the asks after each
//! iteration ([`State::take_power_requests`]), each output's in the order they came, and
//! carries them out through what the app wants of the monitors and the outputs'
//! configuration (`BackendControl::set_power`), whose pure table of [`PowerHold`] keeps why
//! each monitor is held off and which ask lets it on again (`OutputWishes::powered`). An
//! output asked off from outside stays off through the input's wake.
//!
//! The backend tells the state which outputs it powered ([`State::set_output_powered`]):
//! off once the output shows nothing (its CRTC is off, not while it is still turning off at
//! a pending flip), which the policy's world shows and each output-power control of the
//! output is told (`mode`); it also marks an output that is off as not lit and not paced, as
//! it does while the session is paused. It tells of an ask it refused
//! ([`State::power_answered`]): the controls of a refused output are told its mode as it
//! stays, and those that asked of a backend that cannot power outputs (nested, headless)
//! are told `failed`. A control of an output that goes is told `failed` too.

mod controls;
mod hold;
#[cfg(all(test, feature = "testkit"))]
mod tests;

pub(crate) use hold::{PowerAsk, PowerHold};

use std::collections::{BTreeMap, BTreeSet};

use koke_time::Clock;
use smithay::output::Output;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;

use super::State;
use super::census_keys::SHELL_OUTPUT_POWERS;
use super::client::ClientCaps;
use super::policy::bridge::Change;
use crate::input::OutputId;
use crate::output::configure::{HeadId, Power};
use crate::protocols::output_power::{self, OutputPower, OutputPowerHandler, OutputPowerId};
use controls::Controls;

/// What the backend did with the power asked of an output, when it did not carry it out.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PowerAnswer {
    /// It tried, and the output stays as it was (KMS refused it, at once or at the flip).
    Refused,
    /// It cannot power outputs at all (the nested and headless backends).
    Unsupported,
}

/// What the outputs' power is to become, and the clients' power controls.
pub(super) struct PowerState {
    /// The asks of each output the loop has not taken, in order; none that a later one
    /// supersedes (so at most one of each kind).
    asks: BTreeMap<OutputId, Vec<PowerAsk>>,
    /// The heads the input's wake is for: those whose output the DPMS timeout asked off (or
    /// whose power on was refused since), until the wake asks their output on. Kept by head,
    /// not by output: an output that goes (its head disabled) and comes back on the same head
    /// held off for the idleness (the backend's wishes keep its monitor's reasons) is still
    /// the wake's.
    wakeable: BTreeSet<HeadId>,
    /// The heads the asks taken last let on after a sleep, until the next take.
    resuming: BTreeSet<HeadId>,
    controls: Controls,
}

impl PowerState {
    /// Creates the `zwlr_output_power_manager_v1` global on `display`, for the clients that
    /// hold [`ClientCaps::OUTPUT_POWER`].
    pub(super) fn new(display: &DisplayHandle) -> Self {
        // The global lives as long as the display.
        let _global = output_power::create_global::<State>(
            display,
            ClientCaps::filter(ClientCaps::OUTPUT_POWER),
        );
        Self {
            asks: BTreeMap::new(),
            wakeable: BTreeSet::new(),
            resuming: BTreeSet::new(),
            controls: Controls::default(),
        }
    }
}

impl State {
    /// Asks the backend to power output `id` as `ask` says (the loop carries it out). Of the
    /// asks for the output the loop has not taken, those `ask` supersedes are dropped.
    pub(crate) fn request_output_power(&mut self, id: OutputId, ask: PowerAsk) {
        if self.outputs.get(id).is_none() {
            return;
        }
        let asks = self.power.asks.entry(id).or_default();
        asks.retain(|&earlier| !ask.supersedes(earlier));
        asks.push(ask);
    }

    /// The asks the outputs are to take, by head, in output order and each output's in the
    /// order they came; the asks are taken. An ask for an output that went is dropped. The
    /// backend answers what it does not carry out ([`Self::power_answered`]) before the
    /// next take.
    pub(crate) fn take_power_requests(&mut self) -> Vec<(HeadId, PowerAsk)> {
        self.power.controls.asks_taken();
        let taken: Vec<(HeadId, PowerAsk)> = std::mem::take(&mut self.power.asks)
            .into_iter()
            .filter_map(|(id, asks)| Some((self.outputs.get(id)?.head, asks)))
            .flat_map(|(head, asks)| asks.into_iter().map(move |ask| (head, ask)))
            .collect();
        self.power.resuming = taken
            .iter()
            .filter(|(_, ask)| *ask == PowerAsk::Resume)
            .map(|(head, _)| *head)
            .collect();
        taken
    }

    /// The backend powered output `id` on or off: off once it shows nothing. The policy and
    /// the output's power controls are told when that changes.
    pub(crate) fn set_output_powered(&mut self, id: OutputId, powered: bool) {
        if self.outputs.set_powered(id, powered) {
            let power = if powered { Power::On } else { Power::Off };
            self.power.controls.tell(id, power);
            self.tell_policy(Change::Outputs);
            self.poll_policy();
        }
    }

    /// The backend did not carry out the power last asked of the output on `head` (see
    /// [`PowerAnswer`]): its controls are told its mode as it stays, or, when the backend
    /// cannot power outputs, those that asked are told `failed`. An output whose power on
    /// was refused is left to the input's wake to ask again, and one let on after a sleep to
    /// the next sign that the sleep is over too.
    pub(crate) fn power_answered(&mut self, head: HeadId, answer: PowerAnswer) {
        let Some(id) = self.outputs.by_head(head) else {
            return;
        };
        match answer {
            PowerAnswer::Refused => {
                let powered = self.outputs.get(id).is_some_and(|entry| entry.powered);
                if !powered {
                    self.power.wakeable.insert(head);
                    if self.power.resuming.contains(&head) {
                        self.still_off_for_the_sleep(id);
                    }
                }
                let power = if powered { Power::On } else { Power::Off };
                self.power.controls.tell(id, power);
            }
            PowerAnswer::Unsupported => self.power.controls.fail_asked(id),
        }
    }

    /// Output `id` went (or its head was disabled): its power controls are told `failed`.
    /// The input's wake stays its head's, for an output that comes back there.
    pub(super) fn power_output_gone(&mut self, id: OutputId) {
        self.power.controls.fail_output(id);
    }

    /// The DPMS timeout came: every output is asked off for the idleness, and is the input's
    /// wake's to ask on again.
    pub(super) fn dpms_idle(&mut self) {
        let outputs: Vec<(OutputId, HeadId)> = self
            .outputs
            .iter()
            .map(|(id, entry)| (id, entry.head))
            .collect();
        for (id, head) in outputs {
            self.request_output_power(id, PowerAsk::IdleOff);
            self.power.wakeable.insert(head);
        }
    }

    /// The user was active: with `[power] wake_on_input`, the outputs the DPMS timeout put
    /// off are asked on again ([`PowerAsk::Wake`]: not those held off from outside), unless
    /// the machine is going to sleep (`app::sleep`). A head without an output now waits for
    /// the next input after one comes back. A sleep nothing told the end of is over then, with
    /// or without `wake_on_input`.
    pub(super) fn wake_outputs(&mut self) {
        if self.sleep_holds_input(self.clock.now()) {
            return;
        }
        self.sleep_is_over("input");
        if self.power.wakeable.is_empty() || !self.config().power.wake_on_input {
            return;
        }
        for head in std::mem::take(&mut self.power.wakeable) {
            match self.outputs.by_head(head) {
                Some(id) => self.request_output_power(id, PowerAsk::Wake),
                None => {
                    self.power.wakeable.insert(head);
                }
            }
        }
    }

    /// The asks of an output for `power` in so many words, as kokectl's `output … power`
    /// makes them: an on also lets on what a sleep holds off, whatever was told of its end,
    /// unless the machine still waits to sleep (the wake lets it on then).
    pub(crate) fn explicit_asks(&self, power: Power) -> Vec<PowerAsk> {
        let after_a_sleep =
            (power == Power::On && !self.sleep_is_pending()).then_some(PowerAsk::Resume);
        after_a_sleep
            .into_iter()
            .chain([PowerAsk::explicit(power)])
            .collect()
    }

    /// Asks `ask` of every output that does not have its way already: as the backend
    /// powered it, or as it was asked last since. Returns the outputs asked.
    pub(super) fn ask_every_output(&mut self, ask: PowerAsk) -> Vec<OutputId> {
        let asked: Vec<OutputId> = self
            .outputs
            .iter()
            .filter(|&(id, entry)| {
                let shown = if entry.powered { Power::On } else { Power::Off };
                let pending = self.power.asks.get(&id).and_then(|asks| asks.last());
                pending.map_or(shown, |last| last.power()) != ask.power()
            })
            .map(|(id, _)| id)
            .collect();
        for &id in &asked {
            self.request_output_power(id, ask);
        }
        asked
    }

    /// The output of `output`, a client's wl_output, in the outputs table.
    fn output_of_resource(&self, output: &WlOutput) -> Option<OutputId> {
        let output = Output::from_resource(output)?;
        self.outputs
            .iter()
            .find_map(|(id, entry)| (entry.output == output).then_some(id))
    }
}

impl OutputPowerHandler for State {
    fn new_output_power(&mut self, power: OutputPower, output: &WlOutput) {
        let Some(id) = self.output_of_resource(output) else {
            power.failed();
            return;
        };
        let powered = self.outputs.get(id).is_some_and(|entry| entry.powered);
        power.mode(if powered { Power::On } else { Power::Off });
        let tracked = self.census.track(SHELL_OUTPUT_POWERS);
        self.power.controls.insert(power, id, tracked);
    }

    fn output_power_set(&mut self, id: OutputPowerId, power: Power) {
        let Some(output) = self.power.controls.asked(id) else {
            return;
        };
        if power == Power::On && !self.sleep_holds_input(self.clock.now()) {
            self.sleep_is_over("an output-power client");
        }
        let ask = PowerAsk::explicit(power);
        tracing::debug!(?ask, "an output-power client asks an output's power");
        self.request_output_power(output, ask);
    }

    fn output_power_gone(&mut self, id: OutputPowerId) {
        self.power.controls.remove(id);
    }
}
