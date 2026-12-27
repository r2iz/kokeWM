// SPDX-License-Identifier: GPL-3.0-or-later
//! What a client's bell does (xdg-system-bell; ADR-035): it flashes the frame of the window
//! it rings for, or an output's edge, starts `[bell] command`, and is told to the policy.
//!
//! - A client's rings count [`RING_SPACING`] apart; one that comes sooner does nothing. The
//!   command is asked for that far apart too, and starts unless the last one still runs; and
//!   so far apart are the flashes at one place, whoever rings.
//! - While the session is locked, a ring is told to the policy alone.
//! - A flash is drawn on the scanouts alone (as a pick's cover: `app::screenshot`): no
//!   capture shows it, and an output that shows one scans no client buffer out directly
//!   meanwhile. It lies over the windows in front of the one it marks, so that a ring from
//!   behind them is seen; but a fullscreen window in front is covered by its own alone, and
//!   none is drawn while a mode (an overview, the cube) draws the windows elsewhere, nor for a
//!   window that is not shown. It is drawn past the warp of a zoomed output, whose edge
//!   flashes in its windows' stead.
//! - A flash asks for frames only while an output draws it ([`flash::Flashes::needs_frame`]).

mod flash;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::BTreeSet;
use std::time::Duration;

use koke_geom::{GlobalLogical, Rect};
use koke_time::{Clock, MonoTime};
use smithay::backend::renderer::Color32F;
use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::State;
use super::client::ClientState;
use super::policy::bridge::Change;
use super::windows::root_surface;
use crate::elements::scene::{ScanoutShape, SceneScanoutShape};
use crate::input::OutputId;
use crate::input::binding::Action;
use crate::protocols::system_bell::SystemBellHandler;
use crate::wm::WindowId;
use crate::wm::ops::WindowMode;
use flash::{Flashes, Marked};

/// How far apart are the rings of a client that count, the flashes of a window or an output's
/// edge whoever rings, and the starts of the command: a place flashes at most twice in a
/// second, under the three times that may harm photosensitive people.
pub(super) const RING_SPACING: Duration = Duration::from_millis(500);

/// How wide a flash's band is, inside the edge it marks, in logical pixels.
const WIDTH: f64 = 4.0;

/// A flash's color while it is whole: an amber, in the blend space.
const COLOR: [f32; 3] = [1.0, 0.65, 0.1];

/// Where an output's scene has the windows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Windows {
    /// Where they rest.
    InPlace,
    /// Where the output's warp (the zoom, the fisheye) moves them to.
    Warped,
    /// Behind the lock, or where a mode draws them.
    Away,
}

/// Lets through what comes [`RING_SPACING`] or longer after the last it let through.
#[derive(Debug, Default)]
pub(super) struct Spacing {
    last: Option<MonoTime>,
}

impl Spacing {
    pub(super) fn admits(&mut self, now: MonoTime) -> bool {
        let admits = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= RING_SPACING);
        if admits {
            self.last = Some(now);
        }
        admits
    }
}

#[derive(Debug, Default)]
pub(super) struct Bell {
    flashes: Flashes,
    command: Spacing,
}

impl SystemBellHandler for State {
    fn bell_rung(&mut self, client: &Client, surface: Option<WlSurface>) {
        let now = self.clock.now();
        if client
            .get_data::<ClientState>()
            .is_some_and(|client| client.bell_counts(now))
        {
            let window = surface.and_then(|surface| self.window_rung(&surface));
            self.ring(window, now);
        }
    }
}

impl State {
    /// The mapped window a ring for `surface` is of: the one whose toplevel, subsurface or
    /// popup it is.
    fn window_rung(&self, surface: &WlSurface) -> Option<WindowId> {
        let root = root_surface(surface);
        self.window_of(&root)
            .or_else(|| self.popup_window_of(&root))
            .filter(|&id| self.windows.is_mapped(id))
    }

    /// A ring that counts, of `window` if it names a mapped one.
    fn ring(&mut self, window: Option<WindowId>, now: MonoTime) {
        self.tell_policy(Change::Bell(window));
        self.poll_policy();
        if self.session_locked() {
            return;
        }
        let bell = &self.config().bell;
        let (visual, command) = (bell.visual, bell.command.clone());
        if visual
            && let Some(marked) = self.marked_by(window)
            && self.bell.flashes.start(marked, now)
        {
            let outputs = self.outputs_flashing(marked);
            self.redraw_scanout_of(outputs);
        }
        if let Some(command) = command
            && self.bell.command.admits(now)
        {
            self.ask_backend(Action::BellCommand(command));
        }
    }

    /// What a ring of `window` flashes: the window while it is shown; without one, the monitor
    /// the pointer is on, else the first.
    fn marked_by(&self, window: Option<WindowId>) -> Option<Marked> {
        match window {
            Some(id) => self.windows.is_shown(id).then_some(Marked::Window(id)),
            None => self
                .pointer_monitor()
                .or_else(|| self.outputs.monitors().next().map(|(id, _)| id))
                .map(Marked::Output),
        }
    }

    /// The outputs that show a flash of `marked`.
    fn outputs_flashing(&self, marked: Marked) -> BTreeSet<OutputId> {
        let shows = |id: &OutputId| {
            self.output_frame(*id).is_some_and(|frame| {
                let area = frame.logical_rect().to_f64();
                self.flash_rect(marked, *id, &area).is_some()
            })
        };
        self.outputs
            .iter()
            .map(|(id, _)| id)
            .filter(shows)
            .collect()
    }

    /// The flashes output `id`, of `area`, shows in its scene for `target`, front to back.
    pub(super) fn scene_flashes(
        &mut self,
        id: OutputId,
        area: &Rect<f64, GlobalLogical>,
        target: MonoTime,
        windows: Windows,
    ) -> Vec<SceneScanoutShape> {
        let going = self.bell.flashes.begin(id, target);
        if windows == Windows::Away || going.is_empty() {
            return Vec::new();
        }
        let mut shapes = Vec::new();
        for flash in going {
            let Some(rect) = self.flash_rect(flash.marked, id, area) else {
                continue;
            };
            let rect = if windows == Windows::Warped {
                *area
            } else {
                rect
            };
            if !self.bell.flashes.has_room(id, &flash, rect) {
                continue;
            }
            self.bell.flashes.drew(id, &flash);
            let a = flash.opacity(target);
            let [r, g, b] = COLOR.map(|c| c * a);
            shapes.push(SceneScanoutShape {
                id: flash.id,
                shape: ScanoutShape::Border {
                    rect,
                    radius: 0.0,
                    width: WIDTH,
                    color: Color32F::new(r, g, b, a),
                },
            });
        }
        shapes
    }

    /// The edge a flash of `marked` goes along on output `id` of `area`; `None`: the output
    /// shows none of it.
    fn flash_rect(
        &self,
        marked: Marked,
        id: OutputId,
        area: &Rect<f64, GlobalLogical>,
    ) -> Option<Rect<f64, GlobalLogical>> {
        let desk = self.outputs.desk_of(id);
        let on_it = |window| {
            let rect = self.windows.rect(window)?;
            (self.windows.desk(window) == desk && rect.intersects(area)).then_some(rect)
        };
        match marked {
            Marked::Output(output) => {
                (output == id && !self.has_front_fullscreen(id)).then_some(*area)
            }
            Marked::Window(window) => {
                let rect = on_it(window).filter(|_| self.windows.is_shown(window))?;
                let behind_fullscreen = self
                    .windows
                    .shown()
                    .map(|(id, _, _)| id)
                    .take_while(|&id| id != window)
                    .any(|id| {
                        self.windows.mode(id) == Some(WindowMode::Fullscreen) && on_it(id).is_some()
                    });
                (!behind_fullscreen).then_some(rect)
            }
        }
    }

    /// Whether output `id`'s latest scene, drawn for `target`, has a flash that goes on.
    pub(super) fn bell_needs_frame(&self, id: OutputId, target: MonoTime) -> bool {
        self.bell.flashes.needs_frame(id, target)
    }

    /// Output `id` went.
    pub(super) fn bell_output_gone(&mut self, id: OutputId) {
        self.bell.flashes.output_gone(id);
    }
}
