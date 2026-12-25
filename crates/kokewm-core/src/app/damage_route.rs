// SPDX-License-Identifier: GPL-3.0-or-later
//! Which outputs a client's change of its surfaces can change (judgment-log 146.5): a
//! commit asks the outputs that show or draw its window, its panel's or lock surface's
//! output, or every output when that is not known; a subsurface that lost its parent
//! without a commit asks every output.
//!
//! A commit of a window is routed only while the window rests: fx holds nothing for it
//! but a static opacity, no capture samples it offscreen, and it does not close with a
//! ghost. Its route is the outputs whose frames on screen or on their way hold it
//! (`app::drawn_roots`, every output whose screen is not known among them), the outputs it
//! is drawn on now, and the output that paces it. A commit of a panel's subsurface or popup
//! or of a lock surface asks that surface's output (no other output draws them outside a
//! mode; a panel's own commit asks every output through the layers' change). Anything else
//! (the cursor's surface, a drag's icon, the input method's popups, an orphan), and every
//! commit while a mode, the cube, a declared mode or fx's in-place switcher draws windows
//! away from where they rest, asks every output.
//!
//! Smithay applies nothing when a `wl_subsurface` is destroyed with nothing pending, so no
//! commit or destroy handler runs and nothing records damage; the output that showed the
//! child would keep it. [`State::follow_orphaned_subsurfaces`] finds those as the requests
//! are taken (each take reads up to 256 of the subsurfaces in turn, `app::frame_callbacks`)
//! and asks every output once; so does the idle maintenance, which reads them all about once
//! a second (`State::pace_waiting_orphans`). The subsurfaces of a destroyed surface lose
//! their parent with it, whose destruction asks every output itself: no look counts that
//! loss again. A surface made a subsurface again (of the same parent or
//! another) leaves its earlier parent's tree the same way, and may have a parent again
//! before that look: [`State::subsurface_made`] asks every output once then.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::BTreeSet;

use koke_time::Clock;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::State;
use super::redraw::Route;
use super::windows::root_surface;
use crate::input::OutputId;
use crate::wm::WindowId;

/// What a committed surface's tree is drawn as, when that is known.
enum Root {
    /// One of window `id`'s surfaces (its toplevel's tree, its popups').
    Window(WindowId),
    /// A layer surface's tree or popups, or a lock surface's tree: drawn on that output
    /// alone.
    OnOutput(OutputId),
}

impl State {
    /// Where `surface`'s applied commit asks for frames (see the module documentation).
    pub(super) fn commit_route(&self, surface: &WlSurface, paced: Option<OutputId>) -> Route {
        #[cfg(test)]
        if self.route_everything {
            return Route::Everywhere;
        }
        // A paced commit always includes its pacer. When that already
        // covers every output, no window geometry or tree lookup is needed.
        if let Some(id) = paced {
            let mut heads = self.outputs.iter();
            if heads.next().is_some_and(|(head, _)| head == id) && heads.next().is_none() {
                return Route::Everywhere;
            }
        }
        if self.draws_across_outputs() {
            return Route::Everywhere;
        }
        let mut outputs = BTreeSet::new();
        match self.root_of(surface) {
            Some(Root::Window(id)) if self.window_rests(id) => {
                let showing = self.outputs.iter().map(|(o, _)| o);
                outputs.extend(showing.filter(|&o| self.drawn_roots.may_show(o, id)));
                outputs.extend(self.outputs_drawing(id));
            }
            Some(Root::OnOutput(o)) => {
                outputs.insert(o);
            }
            Some(Root::Window(_)) | None => return Route::Everywhere,
        }
        outputs.extend(paced);
        Route::Outputs(outputs)
    }

    /// Records that every output may show something new if a subsurface lost its parent
    /// since the last look without a commit (`app::frame_callbacks` keeps the subsurfaces).
    pub(super) fn follow_orphaned_subsurfaces(&mut self) {
        if self.frame_callbacks.new_orphans() > 0 {
            self.redraw_destroyed();
        }
    }

    /// `surface` was made a subsurface (`wl_subcompositor.get_subsurface`). Made one again,
    /// Smithay took it out of its earlier parent's tree at once and applied nothing for it:
    /// the outputs that showed it there are told by no commit, so every output is asked once.
    pub(super) fn subsurface_made(&mut self, surface: &WlSurface) {
        if self.follow_subsurface(surface) {
            self.redraw_destroyed();
        }
    }

    /// Makes every commit ask every output, as before the damage was kept per output: the
    /// comparison side of the equivalence tests (`app::frame_loop`).
    #[cfg(test)]
    pub(crate) fn route_every_commit_everywhere(&mut self) {
        self.route_everything = true;
    }

    /// The root `surface`'s tree is drawn as: a subsurface's is its root's, a popup's is its
    /// window's or its panel's; `None` for anything else.
    fn root_of(&self, surface: &WlSurface) -> Option<Root> {
        let root = root_surface(surface);
        if let Some(id) = self
            .window_of(&root)
            .or_else(|| self.popup_window_of(&root))
        {
            return Some(Root::Window(id));
        }
        self.layer_output_of(&root)
            .or_else(|| self.lock_surface_output(&root))
            .map(Root::OnOutput)
    }

    /// Whether window `id` is drawn where and as it rests and nothing draws it elsewhere: fx
    /// holds nothing for it but a static opacity, no capture samples it, and it does not
    /// close with a ghost.
    fn window_rests(&self, id: WindowId) -> bool {
        self.capture_interval(id).is_none()
            && !self.closing_windows().any(|closing| closing == id)
            && self.fx.rests(id, self.clock.now())
    }

    /// Whether something draws windows away from where they rest: a mode, the cube, a
    /// declared mode, fx's in-place switcher.
    fn draws_across_outputs(&self) -> bool {
        self.modes_draw_windows() || self.fx.in_place().is_some()
    }
}
