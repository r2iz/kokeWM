// SPDX-License-Identifier: GPL-3.0-or-later
//! Drag and drop between clients (wl_data_device; m2-plan A11).
//!
//! A client's `start_drag` on the seat's implicit grab (a pointer button it got the press
//! of is down) becomes Smithay's DnD grab: no client has the pointer while it lasts, the
//! drag is offered to the surface under the pointer, dropped there on the release (or
//! cancelled over nothing, or where nothing accepts it), and then the surface under the
//! pointer has it again. A drop that a client takes gives the window it landed on the focus,
//! as a press there would: a file manager answers a drop with a menu (KIO's Move Here, Copy
//! Here, Link Here) whose grab holds only on the focused window (S5). A drop that nothing
//! takes leaves the keyboard where it was. A drag starts only from the surface that got the
//! press, or from a surface it is a subsurface of (as mutter checks; toolkits name the
//! window's surface): a drag on another client's press (whose serial a client may guess) is
//! cancelled (m2-plan 15.4, CP-M2-1 N3), and so is one from another surface of the client
//! that pressed (B6-06). Smithay has already checked that the drag's serial is the implicit
//! grab's (the first press of the buttons held), so the drag does not also need the latest
//! press its client got (`app::client::got_user_action`, which a popup's grab does): a
//! second button pressed during the grab moves that on, and the first press's drag must
//! still start (CP-M3-1a D2-3).
//!
//! The drag's icon follows the pointer right under the cursor (`SceneSnapshot::drag_icon`),
//! moved by the offsets its commits carry; it is on the outputs it touches and told the
//! largest of their scales (`app::pointer_surfaces`). A popup's grab ends as the drag
//! starts. Smithay's grab ends a drag by itself only with the surface it started on; a drag
//! whose source the client destroyed (as it does to cancel it) ends after the dispatch that
//! destroyed it.
//!
//! A client may attach a window to its drag (`app::toplevel_drag`), which goes with the
//! pointer then.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::any::Any;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use koke_geom::{GlobalLogical, Point};
use koke_resource::census::Tracked;
use koke_time::Clock;
use smithay::backend::input::InputTime;
use smithay::input::Seat;
use smithay::input::dnd::{
    DnDGrab, DndAction, DndGrabHandler, DndTarget, GrabType, Source, SourceMetadata,
};
use smithay::input::pointer::Focus;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point as SmithayPoint, SERIAL_COUNTER, Serial};
use smithay::wayland::compositor::{SurfaceAttributes, get_parent, with_states};
use smithay::wayland::selection::data_device::WaylandDndGrabHandler;

use super::State;
use super::census_keys::DRAGS;
use super::input::micros;
use super::interactive::CarryEnd;
use crate::capture::{HideFrom, PictureOf};
use crate::elements::scene::SceneSurface;
use crate::geom_bridge::{global_point_f64_from_smithay, global_point_from_smithay};

/// The drag in progress: it lasts exactly as long as its grab of the pointer.
pub(super) struct Drag {
    icon: Option<DragIcon>,
    /// Whether the drag's source lives on.
    source: Arc<dyn IsAlive + Send + Sync>,
    /// That source, unless the drag is the client's own affair (it named none).
    data_source: Option<WlDataSource>,
    /// The user's release ends the drag, which carries windows, and its client did not hear of
    /// the drop yet ([`SharedSource::cancel`]).
    released: Arc<AtomicBool>,
    /// The surface it started from, and what that was a part of then: its icon is hidden from
    /// the captures as they are (ADR-045).
    origin: WlSurface,
    of: Option<PictureOf>,
    _counted: Tracked,
}

/// The icon of a drag, and where its top-left corner is from the pointer.
struct DragIcon {
    surface: WlSurface,
    offset: Point<i32, GlobalLogical>,
}

impl WaylandDndGrabHandler for State {
    /// Starts the drag (replacing the one in progress, if any) on the pointer's implicit
    /// grab, from the surface pressed. A finger or a pen that began it holds the pointer
    /// (ADR-050), so a drag that is not the pointer's is cancelled.
    fn dnd_requested<S: Source>(
        &mut self,
        source: S,
        origin: WlSurface,
        icon: Option<WlSurface>,
        seat: Seat<Self>,
        serial: Serial,
        type_: GrabType,
    ) {
        let pointer = self.seat.pointer.clone();
        if seat != self.seat.seat {
            source.cancel();
            return;
        }
        let start = match type_ {
            GrabType::Pointer => pointer.grab_start_data(),
            GrabType::Touch => None,
        };
        let Some(start) = start else {
            tracing::debug!("cancelling a drag without the pointer's implicit grab");
            source.cancel();
            return;
        };
        let from_pressed = start
            .focus
            .as_ref()
            .is_some_and(|(pressed, _)| originates_on(&origin, pressed));
        if !from_pressed {
            tracing::debug!("cancelling a drag whose origin is not the surface pressed");
            source.cancel();
            return;
        }
        // A menu's grab outlives the press it is of; no release would end a drag of it.
        if self.input.buttons().is_empty() {
            tracing::debug!("cancelling a drag without a button down");
            source.cancel();
            return;
        }
        let data_source = (&source as &dyn Any).downcast_ref().cloned();
        let source = Arc::new(source);
        let released = Arc::new(AtomicBool::new(false));
        let shared = SharedSource {
            source: Arc::clone(&source),
            released: Arc::clone(&released),
        };
        let grab = DnDGrab::new_pointer(&self.display, start, shared, seat);
        // Replacing a grab ends it: the drag in progress is cancelled (`cancelled` below),
        // so the new drag is recorded only afterwards.
        pointer.set_grab(self, grab, serial, Focus::Clear);
        // A popup's grab ends: this grab took the pointer from it.
        self.follow_focus();
        // So does the move of the window that drag carried.
        self.finish_interactive();
        if !pointer.has_grab(serial) {
            // One of these gave the pointer up again, which cancelled the drag.
            return;
        }
        self.drag = Some(Drag {
            icon: icon.map(|surface| DragIcon {
                surface,
                offset: Point::new(0, 0),
            }),
            source,
            data_source,
            released,
            of: self.picture_of(&origin),
            origin,
            _counted: self.census.track(DRAGS),
        });
        self.show_pointer_surfaces();
        self.redraw_scene();
        self.follow_toplevel_drag();
    }
}

/// Smithay calls these with the pointer locked: they must not touch the pointer.
impl DndGrabHandler for State {
    fn dropped(
        &mut self,
        _target: Option<DndTarget<'_, Self>>,
        validated: bool,
        _seat: Seat<Self>,
        location: SmithayPoint<f64, Logical>,
    ) {
        // A window the drag carries keeps the focus.
        self.drop_taken = validated && self.interactive.carried().is_none();
        self.toplevel_drag_ended(CarryEnd::Dropped, global_point_f64_from_smithay(location));
        self.forget_drag();
    }

    fn cancelled(&mut self, _seat: Seat<Self>, location: SmithayPoint<f64, Logical>) {
        self.toplevel_drag_ended(CarryEnd::Cancelled, global_point_f64_from_smithay(location));
        self.forget_drag();
    }
}

impl State {
    /// Ends the drag in progress if its source went: the drag is cancelled, which the
    /// surface it is over sees as its leave, and the surface under the pointer has the
    /// pointer again. The input path calls this before every event.
    pub(super) fn end_drag_without_source(&mut self) {
        if self.drag.as_ref().is_some_and(|drag| !drag.source.alive()) {
            let pointer = self.seat.pointer.clone();
            let time = InputTime::from_micros(micros(self.clock.now()));
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), time);
            pointer.frame(self);
            self.finish_interactive();
        }
    }

    /// Follows what may have ended the drag, or the move of the window it carried, since the
    /// last input event: its source went, or something else took the pointer's grab.
    pub(super) fn settle_drag(&mut self) {
        self.end_drag_without_source();
        if self.interactive.awaits_finish() {
            self.finish_interactive();
        }
    }

    /// Cancels the drag in progress, if one is: the buttons go up without the user, say. The
    /// rest of its click reaches no client. Outside the pointer.
    pub(super) fn cancel_drag(&mut self) {
        if self.drag.is_some() {
            // Replacing the drag's grab ends it (`cancelled` above).
            self.swallow_click();
            self.finish_interactive();
        }
    }

    /// Cancels the drag in progress if its client may attach windows to it: the user gave it
    /// up (Escape), or its client did.
    pub(super) fn cancel_toplevel_drag(&mut self) {
        if self.drags_toplevels() {
            self.cancel_drag();
        }
    }

    /// The user's release, which the pointer is about to get, ends the drag in progress if one
    /// is: a drop, where nothing takes it too, for a client that attaches windows to its drag.
    pub(super) fn drag_released(&mut self) {
        if self.drags_toplevels()
            && let Some(drag) = &self.drag
        {
            drag.released.store(true, Ordering::Relaxed);
        }
    }

    /// The data source of the drag in progress, which its client may have just destroyed.
    pub(super) fn dragged_source(&self) -> Option<&WlDataSource> {
        self.drag.as_ref()?.data_source.as_ref()
    }

    /// Whether the release just handled dropped the drag where a client took it (it
    /// accepted a mime type and an action): the input path then gives the window there the
    /// focus, as a press there would. Asking forgets it.
    pub(super) fn take_drop(&mut self) -> bool {
        std::mem::take(&mut self.drop_taken)
    }

    /// The icon of the drag in progress, where the scene shows it: its top-left corner at
    /// the pointer, moved by its offsets.
    pub(super) fn drag_icon(&self) -> Option<SceneSurface> {
        let icon = self.drag.as_ref()?.icon.as_ref()?;
        if !icon.surface.is_alive() {
            return None;
        }
        let pointer = self.pointer_location();
        Some(SceneSurface {
            surface: icon.surface.clone(),
            loc: Point::new(
                pointer.x() + f64::from(icon.offset.x()),
                pointer.y() + f64::from(icon.offset.y()),
            ),
        })
    }

    /// From which captures the icon of the drag in progress is hidden.
    pub(super) fn drag_hidden(&self) -> Option<HideFrom> {
        let drag = self.drag.as_ref()?;
        let then = (drag.of.as_ref()).and_then(|of| self.picture_hidden(of));
        let now = (drag.origin.is_alive()).then(|| self.surface_hidden(&drag.origin));
        then.max(now.flatten())
    }

    /// The surface of the drag's icon, for its frame callbacks.
    pub(super) fn drag_icon_surface(&self) -> Option<&WlSurface> {
        Some(&self.drag.as_ref()?.icon.as_ref()?.surface)
    }

    /// Follows a commit of `surface`: the drag's icon moves by the offset it carries, and is
    /// on the outputs it touches now (its new subsurfaces too).
    pub(super) fn drag_icon_committed(&mut self, surface: &WlSurface) {
        let Some(icon) = self
            .drag
            .as_mut()
            .and_then(|drag| drag.icon.as_mut())
            .filter(|icon| icon.surface == *surface)
        else {
            return;
        };
        let delta = with_states(surface, |states| {
            states
                .cached_state
                .get::<SurfaceAttributes>()
                .current()
                .buffer_delta
                .take()
        });
        if let Some(delta) = delta.map(global_point_from_smithay) {
            icon.offset = Point::new(
                icon.offset.x().saturating_add(delta.x()),
                icon.offset.y().saturating_add(delta.y()),
            );
        }
        self.show_pointer_surfaces();
    }

    /// The pointer moved at input time `time_us`: the window the drag carries goes with it, and
    /// the outputs draw the drag's icon where it is now.
    pub(super) fn drag_pointer_moved(&mut self, time_us: u64) {
        self.carried_to_pointer(time_us);
        if self.drag.as_ref().is_some_and(|drag| drag.icon.is_some()) {
            self.redraw_scene();
        }
    }

    /// The drag ended: its icon leaves every output, and is no longer drawn.
    fn forget_drag(&mut self) {
        if let Some(icon) = self.drag.take().and_then(|drag| drag.icon) {
            self.hide_pointer_surface(&icon.surface);
            self.redraw_scene();
        }
    }
}

/// Whether a drag from `origin` may start on the press of `pressed`: `origin` is that
/// surface or one it is a subsurface of. Both are the requesting client's, then (a
/// subsurface's parents are its client's), so this also refuses another client's press.
fn originates_on(origin: &WlSurface, pressed: &WlSurface) -> bool {
    let mut surface = Some(pressed.clone());
    while let Some(current) = surface {
        if current == *origin {
            return true;
        }
        surface = get_parent(&current);
    }
    false
}

/// The source of a drag, shared with the [`Drag`] that watches whether it lives.
struct SharedSource<S> {
    source: Arc<S>,
    released: Arc<AtomicBool>,
}

impl<S: Source> IsAlive for SharedSource<S> {
    fn alive(&self) -> bool {
        self.source.alive()
    }
}

impl<S: Source> Source for SharedSource<S> {
    fn is_client_local(&self, target: &dyn std::any::Any) -> bool {
        self.source.is_client_local(target)
    }

    fn metadata(&self) -> Option<SourceMetadata> {
        self.source.metadata()
    }

    fn accepted(&self, mime_type: Option<String>) {
        self.source.accepted(mime_type);
    }

    fn choose_action(&self, action: DndAction) {
        self.source.choose_action(action);
    }

    fn send(&self, mime_type: &str, fd: OwnedFd) {
        self.source.send(mime_type, fd);
    }

    fn drop_performed(&self) {
        self.released.store(false, Ordering::Relaxed);
        self.source.drop_performed();
    }

    /// Smithay cancels a drop that nothing takes. The client hears that it was a drop first,
    /// as wl_data_source allows, if its drag carries windows: this one's place is final. One
    /// that was taken and not finished is cancelled as well: the client heard of that drop.
    fn cancel(&self) {
        if self.released.load(Ordering::Relaxed) {
            self.drop_performed();
        }
        self.source.cancel();
    }

    fn finished(&self) {
        self.source.finished();
    }
}
