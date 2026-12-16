// SPDX-License-Identifier: GPL-3.0-or-later
//! What clients know of the outputs and their scales, and how they draw for them: wl_output
//! with xdg-output, wp_fractional_scale_v1 and wp_viewporter. The outputs' own globals are
//! created by the backends that own them; what each surface is told to draw at is
//! `app::preferred_scale`'s (which handles fractional-scale); Smithay applies the viewports
//! as surfaces commit.

use smithay::output::Output;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::wayland::fractional_scale::FractionalScaleManagerState;
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::viewporter::ViewporterState;

use crate::app::State;

pub(crate) struct ScaleGlobals {
    _output_manager: OutputManagerState,
    _fractional_scale: FractionalScaleManagerState,
    _viewporter: ViewporterState,
}

impl ScaleGlobals {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            _output_manager: OutputManagerState::new_with_xdg_output::<State>(display),
            _fractional_scale: FractionalScaleManagerState::new::<State>(display),
            _viewporter: ViewporterState::new::<State>(display),
        }
    }
}

impl OutputHandler for State {
    /// A client bound `wl_output` of `output`: the taskbars and the workspace managers that
    /// show the output enter it, and it is counted while it lives (`app::output_bindings`).
    /// Every backend puts an output in the outputs table before any client can bind its
    /// global (before it dispatches the clients), so a bind of one not there is of none
    /// kokeWM shows.
    fn output_bound(&mut self, output: Output, wl_output: WlOutput) {
        self.taskbar_output_bound(&output, &wl_output);
        let Some(id) = self
            .outputs
            .iter()
            .find(|(_, entry)| entry.output == output)
            .map(|(id, _)| id)
        else {
            return;
        };
        self.output_bindings.bound(id, &wl_output);
        self.workspace_output_bound(id, &wl_output);
    }
}
