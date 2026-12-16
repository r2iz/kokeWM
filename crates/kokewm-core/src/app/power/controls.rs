// SPDX-License-Identifier: GPL-3.0-or-later
//! The clients' output power controls (wlr-output-power-management) that are live, by
//! output: each is told its output's mode as the backend powers it, and whether the backend
//! carried out what it asked. A control told `failed` leaves the table (the protocol keeps
//! it inert until its client destroys it).

use std::collections::BTreeMap;

use koke_resource::census::Tracked;

use crate::input::OutputId;
use crate::output::configure::Power;
use crate::protocols::output_power::{OutputPower, OutputPowerId};

/// Where a control's latest `set_mode` stands.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Asked {
    /// Nothing asked since the backend's last answer could come.
    Nothing,
    /// Asked; the loop has not taken it yet.
    Waiting,
    /// Taken by the loop: the backend's answer to the asks it took is about it.
    Taken,
}

struct Control {
    power: OutputPower,
    output: OutputId,
    asked: Asked,
    _tracked: Tracked,
}

/// The live power controls.
#[derive(Default)]
pub(super) struct Controls(BTreeMap<OutputPowerId, Control>);

impl Controls {
    /// Adds `power`, a control of `output`, counted by `tracked`.
    pub(super) fn insert(&mut self, power: OutputPower, output: OutputId, tracked: Tracked) {
        self.0.insert(
            power.id(),
            Control {
                power,
                output,
                asked: Asked::Nothing,
                _tracked: tracked,
            },
        );
    }

    /// Control `id` asked its output's power: the output, if the control is live.
    pub(super) fn asked(&mut self, id: OutputPowerId) -> Option<OutputId> {
        let control = self.0.get_mut(&id)?;
        control.asked = Asked::Waiting;
        Some(control.output)
    }

    /// The loop took the asks: the backend's answers from now on are about those waiting
    /// until now.
    pub(super) fn asks_taken(&mut self) {
        for control in self.0.values_mut() {
            control.asked = match control.asked {
                Asked::Waiting => Asked::Taken,
                Asked::Nothing | Asked::Taken => Asked::Nothing,
            };
        }
    }

    /// Output `output` is `power`: each of its controls is told (as its power changed, or
    /// as it stays after the backend refused a change).
    pub(super) fn tell(&self, output: OutputId, power: Power) {
        for control in self.of(output) {
            control.power.mode(power);
        }
    }

    /// The backend cannot power `output`: the controls whose ask it took are told `failed`.
    pub(super) fn fail_asked(&mut self, output: OutputId) {
        self.fail(|control| control.output == output && control.asked == Asked::Taken);
    }

    /// Output `output` went: each of its controls is told `failed`.
    pub(super) fn fail_output(&mut self, output: OutputId) {
        self.fail(|control| control.output == output);
    }

    /// Control `id` went (destroyed, or with its client).
    pub(super) fn remove(&mut self, id: OutputPowerId) {
        self.0.remove(&id);
    }

    fn of(&self, output: OutputId) -> impl Iterator<Item = &Control> {
        self.0
            .values()
            .filter(move |control| control.output == output)
    }

    fn fail(&mut self, which: impl Fn(&Control) -> bool) {
        self.0.retain(|_, control| {
            if which(control) {
                control.power.failed();
                false
            } else {
                true
            }
        });
    }
}
