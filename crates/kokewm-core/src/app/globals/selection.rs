// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard, the primary selection and drag-and-drop: wl_data_device_manager, the
//! primary selection's manager (only when the configuration kokeWM starts with asks for it;
//! m2-plan decision 4), and the wlr and ext data-control managers, which clipboard managers
//! (cliphist) read and set the selection with, for the clients that hold the data-control
//! cap (`ClientCaps`; every client of the listening socket does, m2-plan 3.35).
//!
//! The selection goes to the client with the keyboard (`app::seat`); drags are `app::dnd`'s.
//! A selection lives as long as its source: once the client that set it ends, there is none,
//! and every client that was offered it is told so (a clipboard manager may set it again).
//! A remote desktop session may offer it too (`app::remote_desktop::clipboard`).

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::os::fd::OwnedFd;

use koke_dbus::mutter::ClipboardUser;
use smithay::input::Seat;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::selection::data_device::{DataDeviceHandler, DataDeviceState};
use smithay::wayland::selection::ext_data_control;
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState,
};
use smithay::wayland::selection::wlr_data_control;
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};

use crate::app::State;
use crate::app::client::ClientCaps;

pub(crate) struct SelectionGlobals {
    pub(crate) data_device: DataDeviceState,
    /// The primary selection's manager, when kokeWM started with it.
    primary: Option<PrimarySelectionState>,
    wlr_data_control: wlr_data_control::DataControlState,
    ext_data_control: ext_data_control::DataControlState,
    /// Whether the primary selection was chosen (once: when kokeWM starts).
    chosen: bool,
}

/// The configuration asks for another primary selection than the one kokeWM started with.
#[derive(Debug, thiserror::Error)]
#[error("the primary selection is chosen when kokeWM starts")]
pub(crate) struct PrimaryChosen;

impl SelectionGlobals {
    /// The clipboard and the data-control managers, without the primary selection until
    /// [`Self::choose_primary`] asks for it.
    pub(super) fn new(display: &DisplayHandle) -> Self {
        let (wlr_data_control, ext_data_control) = data_control(display, None);
        Self {
            data_device: DataDeviceState::new::<State>(display),
            primary: None,
            wlr_data_control,
            ext_data_control,
            chosen: false,
        }
    }

    /// Offers the primary selection, or not: the first call chooses (when kokeWM starts,
    /// before any client connected), and makes the data-control managers offer it too. A
    /// later call that asks for the other choice changes nothing and is refused, since the
    /// clients bound what they were offered.
    pub(crate) fn choose_primary(
        &mut self,
        display: &DisplayHandle,
        primary: bool,
    ) -> Result<(), PrimaryChosen> {
        if self.chosen {
            return if primary == self.primary.is_some() {
                Ok(())
            } else {
                Err(PrimaryChosen)
            };
        }
        self.chosen = true;
        if primary {
            let state = PrimarySelectionState::new::<State>(display);
            let (wlr, ext) = data_control(display, Some(&state));
            // Nobody is told of a disabled global, but it keeps its place in the registry. A
            // seat made for an agent would take a free one and be announced before the
            // user's, to clients that use the first seat alone.
            display.disable_global::<State>(self.wlr_data_control.global());
            display.disable_global::<State>(self.ext_data_control.global());
            self.wlr_data_control = wlr;
            self.ext_data_control = ext;
            self.primary = Some(state);
        }
        Ok(())
    }
}

/// The wlr and ext data-control managers, for the clients that hold the data-control cap;
/// they offer the primary selection of `primary`, if there is one.
fn data_control(
    display: &DisplayHandle,
    primary: Option<&PrimarySelectionState>,
) -> (
    wlr_data_control::DataControlState,
    ext_data_control::DataControlState,
) {
    (
        wlr_data_control::DataControlState::new::<State, _>(
            display,
            primary,
            ClientCaps::filter(ClientCaps::DATA_CONTROL),
        ),
        ext_data_control::DataControlState::new::<State, _>(
            display,
            primary,
            ClientCaps::filter(ClientCaps::DATA_CONTROL),
        ),
    )
}

impl State {
    /// The configuration's `[selection]` applied: the first one (kokeWM's start) chooses the
    /// primary selection; a reload that asks for the other choice keeps it, with an INFO.
    pub(crate) fn selection_configured(&mut self) {
        let primary = self.config().selection.primary;
        if self
            .globals
            .selection
            .choose_primary(&self.display, primary)
            .is_err()
        {
            tracing::info!(
                primary,
                "the primary selection changes when kokeWM starts again"
            );
        }
    }
}

impl SelectionHandler for State {
    /// The remote desktop or input capture session that offers the selection: no other of
    /// the compositor's.
    type SelectionUserData = ClipboardUser;

    fn new_selection(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        seat: Seat<Self>,
    ) {
        self.client_selected(target, source, &seat);
    }

    fn send_selection(
        &mut self,
        _target: SelectionTarget,
        mime_type: String,
        fd: OwnedFd,
        _seat: Seat<Self>,
        session: &ClipboardUser,
    ) {
        self.paste_from_session(*session, mime_type, fd);
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.globals.selection.data_device
    }
}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&mut self) -> &mut PrimarySelectionState {
        self.globals
            .selection
            .primary
            .as_mut()
            .expect("the primary selection's requests come through its global only")
    }
}

impl wlr_data_control::DataControlHandler for State {
    fn data_control_state(&mut self) -> &mut wlr_data_control::DataControlState {
        &mut self.globals.selection.wlr_data_control
    }
}

impl ext_data_control::DataControlHandler for State {
    fn data_control_state(&mut self) -> &mut ext_data_control::DataControlState {
        &mut self.globals.selection.ext_data_control
    }
}
