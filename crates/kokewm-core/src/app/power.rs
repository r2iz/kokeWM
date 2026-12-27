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
    /// The asks of each head's output the loop has not taken, in order; none that a later one
    /// supersedes (so at most one of each kind). Kept by head as `wakeable` is, and for the
    /// same reason: a way back ([`PowerAsk::is_way_back`]) outlives the output it was asked
    /// of, whose monitor stays held off until it is carried out.
    asks: BTreeMap<HeadId, Vec<PowerAsk>>,
    /// The heads the input's wake is for: those whose output the DPMS timeout asked off (or
    /// whose power on was refused since), until the wake asks their output on. Kept by head,
    /// not by output: an output that goes (its head disabled) and comes back on the same head
    /// held off for the idleness (the backend's wishes keep its monitor's reasons) is still
    /// the wake's.
    wakeable: BTreeSet<HeadId>,
    /// The asks taken last end a sleep ([`PowerAsk::Resume`]), until the next take.
    resuming: bool,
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
            resuming: false,
            controls: Controls::default(),
        }
    }
}

impl State {
    /// Asks the backend to power output `id` as `ask` says (the loop carries it out). Of the
    /// asks for the output the loop has not taken, those `ask` supersedes are dropped.
    pub(crate) fn request_output_power(&mut self, id: OutputId, ask: PowerAsk) {
        if let Some(head) = self.outputs.get(id).map(|entry| entry.head) {
            self.request_head_power(head, ask);
        }
    }

    /// [`Self::request_output_power`] of the output on `head`, or, for a way back
    /// ([`PowerAsk::is_way_back`]), of its monitor should it show no output now.
    pub(super) fn request_head_power(&mut self, head: HeadId, ask: PowerAsk) {
        let asks = self.power.asks.entry(head).or_default();
        asks.retain(|&earlier| !ask.supersedes(earlier));
        asks.push(ask);
    }

    /// The asks the backend is to carry out, in head order and each head's in the order they
    /// came; the asks are taken. A way back ([`PowerAsk::is_way_back`]) may be of a head
    /// without an output. The backend answers what it does not carry out
    /// ([`Self::power_answered`]) before the next take.
    pub(crate) fn take_power_requests(&mut self) -> Vec<(HeadId, PowerAsk)> {
        self.power.controls.asks_taken();
        let taken: Vec<(HeadId, PowerAsk)> = std::mem::take(&mut self.power.asks)
            .into_iter()
            .flat_map(|(head, asks)| asks.into_iter().map(move |ask| (head, ask)))
            .collect();
        self.power.resuming = taken.iter().any(|(_, ask)| *ask == PowerAsk::Resume);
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

    /// The backend did not carry out the power last asked of `head` (see [`PowerAnswer`]):
    /// its output's controls are told its mode as it stays, or, when the backend cannot power
    /// outputs, those that asked are told `failed`. A head whose power on was refused is left
    /// to the input's wake to ask again, and, after a sleep, to the next sign that the sleep
    /// is over too; so is one without an output (a mirror), which the input's wake does not ask.
    pub(crate) fn power_answered(&mut self, head: HeadId, answer: PowerAnswer) {
        let output = self.outputs.by_head(head);
        match answer {
            PowerAnswer::Refused => {
                let powered = output
                    .and_then(|id| self.outputs.get(id))
                    .is_some_and(|entry| entry.powered);
                if !powered {
                    self.power.wakeable.insert(head);
                    if self.power.resuming || output.is_none() {
                        self.still_off_for_the_sleep(head);
                    }
                }
                if let Some(id) = output {
                    let power = if powered { Power::On } else { Power::Off };
                    self.power.controls.tell(id, power);
                }
            }
            PowerAnswer::Unsupported => {
                if let Some(id) = output {
                    self.power.controls.fail_asked(id);
                }
            }
        }
    }

    /// Output `id` on `head` went (or its head was disabled): its power controls are told
    /// `failed`, and what was asked of it is dropped but for the ways back
    /// ([`PowerAsk::is_way_back`]). The input's wake stays its head's, for an output that
    /// comes back there.
    pub(super) fn power_output_gone(&mut self, id: OutputId, head: HeadId) {
        self.power.controls.fail_output(id);
        if let Some(asks) = self.power.asks.get_mut(&head) {
            asks.retain(|ask| ask.is_way_back());
        }
    }

    /// The DPMS timeout came: every output is asked off for the idleness, and is the input's
    /// wake's to ask on again.
    pub(super) fn dpms_idle(&mut self) {
        let heads: Vec<HeadId> = (self.outputs.monitors())
            .map(|(_, entry)| entry.head)
            .collect();
        for head in heads {
            self.request_head_power(head, PowerAsk::IdleOff);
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
            if self.outputs.by_head(head).is_some() {
                self.request_head_power(head, PowerAsk::Wake);
            } else {
                self.power.wakeable.insert(head);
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
    /// powered it, or as it was asked last since. Returns the heads of the outputs asked.
    pub(super) fn ask_every_output(&mut self, ask: PowerAsk) -> Vec<HeadId> {
        let asked: Vec<HeadId> = self
            .outputs
            .monitors()
            .filter(|(_, entry)| {
                let shown = if entry.powered { Power::On } else { Power::Off };
                let pending = self.power.asks.get(&entry.head);
                let last = pending.and_then(|asks| asks.last());
                last.map_or(shown, |last| last.power()) != ask.power()
            })
            .map(|(_, entry)| entry.head)
            .collect();
        for &head in &asked {
            self.request_head_power(head, ask);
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
        // A virtual output has no power to set.
        let monitor = |id: &OutputId| self.outputs.get(*id).is_some_and(|entry| !entry.is_virtual);
        let Some(id) = self.output_of_resource(output).filter(monitor) else {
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
