// SPDX-License-Identifier: GPL-3.0-or-later
//! Who controls each output's gamma (wlr-gamma-control; ADR-046), and with what ramp: one
//! control an output, the first that asks.
//!
//! The backend tells the state the steps of the ramps an output's CRTC takes
//! ([`State::set_gamma_steps`]): the nested and headless backends tell none, so their
//! outputs' controls are told `failed`. It reads the output's correction after each iteration
//! ([`State::output_correction`]) and shows it when it can (ADR-046 decision 6: not while the
//! output shows HDR, nor while the session is paused; the control is told nothing of it), and
//! tells of a ramp KMS does not take ([`State::gamma_ramp_refused`]).

use std::collections::BTreeMap;

use koke_resource::census::Tracked;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;

use super::State;
use super::census_keys::SHELL_GAMMA_CONTROLS;
use super::client::ClientCaps;
use crate::input::OutputId;
use crate::output::correction::{GammaRamp, OutputCorrection};
use crate::protocols::gamma_control::{
    self, GammaControl, GammaControlHandler, GammaControlId, MAX_STEPS,
};

/// The control of an output's gamma, and the ramp it set last.
struct Holder {
    control: GammaControl,
    ramp: Option<GammaRamp>,
    _tracked: Tracked,
}

/// The outputs whose CRTC takes gamma ramps, and the clients' controls of them.
pub(super) struct GammaState {
    /// The steps of the ramps each output takes; none of an output that takes no ramp.
    steps: BTreeMap<OutputId, u32>,
    /// The one live control of each output.
    holders: BTreeMap<OutputId, Holder>,
}

impl GammaState {
    /// Creates the `zwlr_gamma_control_manager_v1` global on `display`, for the clients that
    /// hold [`ClientCaps::GAMMA_CONTROL`].
    pub(super) fn new(display: &DisplayHandle) -> Self {
        // The global lives as long as the display.
        let _global = gamma_control::create_global::<State>(
            display,
            ClientCaps::filter(ClientCaps::GAMMA_CONTROL),
        );
        Self {
            steps: BTreeMap::new(),
            holders: BTreeMap::new(),
        }
    }

    /// The control of `output`, if it has one, is told `failed`, and its ramp goes.
    fn fail(&mut self, output: OutputId) {
        if let Some(holder) = self.holders.remove(&output) {
            holder.control.failed();
        }
    }
}

impl State {
    /// The CRTC of output `id` takes gamma ramps of `steps` steps; none, or a number no ramp
    /// may have, for one that takes no ramp. A control granted for other steps is told
    /// `failed`.
    pub(crate) fn set_gamma_steps(&mut self, id: OutputId, steps: Option<u32>) {
        let steps = steps.filter(|steps| (1..=MAX_STEPS).contains(steps));
        let before = match steps {
            Some(steps) => self.gamma.steps.insert(id, steps),
            None => self.gamma.steps.remove(&id),
        };
        if before != steps {
            self.gamma.fail(id);
        }
    }

    /// What the backend is to do to all output `id` shows.
    pub(crate) fn output_correction(&self, id: OutputId) -> OutputCorrection {
        let holder = self.gamma.holders.get(&id);
        OutputCorrection {
            ramp: holder.and_then(|holder| holder.ramp.clone()),
        }
    }

    /// KMS does not take the ramp of output `id`: its control is told `failed`, and the ramp
    /// goes.
    pub(crate) fn gamma_ramp_refused(&mut self, id: OutputId) {
        self.gamma.fail(id);
    }

    /// Output `id` went: its control is told `failed`.
    pub(super) fn gamma_output_gone(&mut self, id: OutputId) {
        self.gamma.steps.remove(&id);
        self.gamma.fail(id);
    }
}

impl GammaControlHandler for State {
    fn grant_gamma_control(&mut self, control: &GammaControl, output: &WlOutput) -> Option<u32> {
        let id = self.output_of_resource(output)?;
        let steps = *self.gamma.steps.get(&id)?;
        if self.gamma.holders.contains_key(&id) {
            tracing::debug!(?id, "another client controls the output's gamma already");
            return None;
        }
        let holder = Holder {
            control: control.clone(),
            ramp: None,
            _tracked: self.census.track(SHELL_GAMMA_CONTROLS),
        };
        self.gamma.holders.insert(id, holder);
        Some(steps)
    }

    fn gamma_ramp_set(&mut self, id: GammaControlId, ramp: GammaRamp) {
        let mut holders = self.gamma.holders.values_mut();
        if let Some(holder) = holders.find(|holder| holder.control.id() == id) {
            holder.ramp = Some(ramp);
        }
    }

    fn gamma_control_gone(&mut self, id: GammaControlId) {
        self.gamma
            .holders
            .retain(|_, holder| holder.control.id() != id);
    }
}
