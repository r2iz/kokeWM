// SPDX-License-Identifier: GPL-3.0-or-later
//! What scale and transform surfaces are told to draw at (m2-plan 4.4, A13, B3): the
//! preferred scale of wp_fractional_scale_v1 (exact, in 120ths), and wl_surface v6's
//! preferred buffer scale (the scale rounded up) and transform; all those of the output the
//! surface is drawn for.
//!
//! - A window's surfaces (its subsurfaces and its popups, which follow their root window
//!   wherever they are) are drawn for the window's output (`State::output_of_window`): the
//!   one of its desk's it overlaps most, kept until another holds 1.5 times as much of it
//!   (`app::windows`), also while the user moves the window (m2-plan 3.17); before the window shows, the
//!   output its corner is on. They are told before the window's initial configure, so that
//!   its first buffer is drawn at them (a popup's before its own initial configure,
//!   `app::popups`); after each commit of the window (which may bring new subsurfaces);
//!   whenever the window's output is chosen again (as it is placed or moved); and whenever
//!   the outputs change, the nested output following the host's scale included.
//! - A surface with an output of its own (a lock surface, `app::lock`; a layer surface and
//!   its popups, `app::layers`) is told that output's by its module, with [`tell_tree`]: a
//!   layer surface as it is created and before its initial configure, and when the outputs
//!   change.
//! - The cursor surface and a drag's icon are told the largest scale of the outputs they
//!   touch (`app::pointer_surfaces`).
//! - A fractional scale object made for a surface that was told nothing yet (a toplevel
//!   before its initial commit, say) is told at once what is known of its output: its
//!   window's, its layer surface's, its own, else the first output's; for one that was,
//!   Smithay tells it what its surface was told.
//!
//! Smithay sends only what changed, so telling the same again sends nothing.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use koke_geom::OutputFrame;
use smithay::desktop::utils::with_surfaces_surface_tree;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{SurfaceData, send_surface_state, with_states};
use smithay::wayland::fractional_scale::{FractionalScaleHandler, with_fractional_scale};

use super::State;
use super::windows::root_surface;
use crate::geom_bridge::transform_to_smithay;
use crate::wm::WindowId;

impl State {
    /// Tells every surface of window `id` the scale and transform it is drawn at.
    pub(super) fn tell_window_scale(&self, id: WindowId) {
        let (Some(record), Some(frame)) = (self.windows.get(id), self.window_scale_frame(id))
        else {
            return;
        };
        record
            .window()
            .with_surfaces(|surface, states| tell(surface, states, &frame));
    }

    /// The frame of the output whose scale and transform window `id`'s surfaces are drawn
    /// at: the window's output.
    fn window_scale_frame(&self, id: WindowId) -> Option<OutputFrame> {
        self.output_of_window(id)
            .and_then(|output| self.output_frame(output))
    }

    /// The frame of the output that `surface`, which was told nothing yet, is drawn for, as
    /// far as it is known: its window's for a surface of a window (one of its subsurfaces
    /// or popups too), its layer surface's for one of a layer surface (or of its popups),
    /// its own for a lock surface, else the first output's.
    fn untold_scale_frame(&self, surface: &WlSurface) -> Option<OutputFrame> {
        let root = root_surface(surface);
        if let Some(id) = self
            .window_of(&root)
            .or_else(|| self.popup_window_of(&root))
        {
            return self.window_scale_frame(id);
        }
        if let Some(frame) = self.layer_frame(&root) {
            return Some(frame);
        }
        self.lock_surfaces()
            .into_iter()
            .find(|(_, lock)| *lock == root)
            .and_then(|(output, _)| self.output_frame(output))
            .or_else(|| self.outputs.first().map(|entry| entry.frame))
    }
}

/// Tells `surface` and its subsurfaces the scale and transform of the output of `frame`.
pub(super) fn tell_tree(surface: &WlSurface, frame: &OutputFrame) {
    with_surfaces_surface_tree(surface, |surface, states| tell(surface, states, frame));
}

/// Tells `surface`, whose states are `states`, the scale and transform of the output of
/// `frame`.
fn tell(surface: &WlSurface, states: &SurfaceData, frame: &OutputFrame) {
    let scale = frame.scale();
    with_fractional_scale(states, |fractional| {
        fractional.set_preferred_scale(scale.as_f64());
    });
    let buffer_scale = i32::try_from(scale.ceil_int().get()).expect("a scale is at most 16");
    send_surface_state(
        surface,
        states,
        buffer_scale,
        transform_to_smithay(frame.transform()),
    );
}

impl FractionalScaleHandler for State {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let told = with_states(&surface, |states| {
            with_fractional_scale(states, |fractional| fractional.preferred_scale().is_some())
        });
        if told {
            return;
        }
        let Some(frame) = self.untold_scale_frame(&surface) else {
            return;
        };
        with_states(&surface, |states| {
            with_fractional_scale(states, |fractional| {
                fractional.set_preferred_scale(frame.scale().as_f64());
            });
        });
    }
}
