// SPDX-License-Identifier: GPL-3.0-or-later
//! What clients ask of the pointer beyond the seat: wp_cursor_shape_manager_v1 (version 2,
//! the newest of the pinned wayland-protocols), whose shapes reach the cursor through
//! `SeatHandler::cursor_image` (`app::cursor`) as `wl_pointer.set_cursor` does; the
//! pointer's constraints (zwp_pointer_constraints_v1), which the input path's gate holds to
//! (`app::input::constraint`); its relative motions (zwp_relative_pointer_manager_v1) and
//! touchpad gestures (zwp_pointer_gestures_v1), which Smithay sends to the surface the
//! pointer is on; and drawing tablets (zwp_tablet_manager_v2, without pads), whose tools the
//! input path hands to the clients that take them (`app::input::tablet`).

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::pointer_constraints::PointerConstraintsState;
use smithay::wayland::pointer_gestures::PointerGesturesState;
use smithay::wayland::pointer_warp::PointerWarpManager;
use smithay::wayland::relative_pointer::RelativePointerManagerState;
use smithay::wayland::tablet_manager::TabletManagerState;

use crate::app::State;
use crate::app::client::ClientCaps;
use smithay::wayland::virtual_pointer::VirtualPointerManagerState;

pub(crate) struct PointerGlobals {
    _virtual_pointer: VirtualPointerManagerState,
    _cursor_shape: CursorShapeManagerState,
    _constraints: PointerConstraintsState,
    _warp: PointerWarpManager,
    _relative: RelativePointerManagerState,
    _gestures: PointerGesturesState,
    _tablets: TabletManagerState,
}

impl PointerGlobals {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            _virtual_pointer: VirtualPointerManagerState::new::<State, _>(
                display,
                ClientCaps::filter(ClientCaps::VIRTUAL_POINTER),
            ),
            _cursor_shape: CursorShapeManagerState::new::<State>(display),
            _constraints: PointerConstraintsState::new::<State>(display),
            _warp: PointerWarpManager::new::<State>(display),
            _relative: RelativePointerManagerState::new::<State>(display),
            _gestures: PointerGesturesState::new::<State>(display),
            _tablets: TabletManagerState::new::<State>(display),
        }
    }
}
