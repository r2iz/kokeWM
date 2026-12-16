// SPDX-License-Identifier: GPL-3.0-or-later
//! The protocol globals served by Smithay's implementations, grouped by concern (m2-plan
//! 4.6), so that the state does not hold them one by one: each group holds its protocols'
//! states, and a protocol joins the group of its concern. kokeWM's own protocol
//! implementations join a group when the group creates their globals (xdg-foreign's in
//! `shell`, color-management's in `color`); those an app module holds (the input method's,
//! the virtual keyboard's, idle-notify) are not here.
//!
//! The seat is not a global of these groups: the app's seat holds it with its devices.

mod activation;
mod color;
mod keyboard;
mod pointer;
mod present;
mod scale;
mod selection;
mod session;
mod shell;
mod timing;

use smithay::reexports::wayland_server::DisplayHandle;

pub(crate) use activation::ActivationGlobals;
pub(crate) use color::ColorGlobals;
pub(crate) use keyboard::KeyboardGlobals;
pub(crate) use pointer::PointerGlobals;
pub(crate) use present::PresentGlobals;
pub(crate) use scale::ScaleGlobals;
pub(crate) use selection::SelectionGlobals;
pub(crate) use session::SessionGlobals;
pub(crate) use shell::ShellGlobals;
pub(crate) use timing::TimingGlobals;

/// The globals of every concern.
pub(crate) struct Globals {
    pub(crate) shell: ShellGlobals,
    pub(crate) present: PresentGlobals,
    pub(crate) selection: SelectionGlobals,
    pub(crate) keyboard: KeyboardGlobals,
    pub(crate) session: SessionGlobals,
    pub(crate) activation: ActivationGlobals,
    #[expect(
        dead_code,
        reason = "held for its globals: the cursor's requests reach SeatHandler::cursor_image"
    )]
    pub(crate) pointer: PointerGlobals,
    #[expect(
        dead_code,
        reason = "held for its globals: their handlers need none of their states"
    )]
    pub(crate) scale: ScaleGlobals,
    #[expect(
        dead_code,
        reason = "held for its globals: Smithay holds back the commits, app::frame_callbacks \
                  clears what holds them"
    )]
    pub(crate) timing: TimingGlobals,
    #[expect(
        dead_code,
        reason = "held for its global: the objects it makes keep what they need"
    )]
    pub(crate) color: ColorGlobals,
}

impl Globals {
    /// Creates the globals on `display` (the dmabuf global waits for the renderer's
    /// formats: `State::advertise_dmabuf`).
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        Self {
            shell: ShellGlobals::new(display),
            present: PresentGlobals::new(display),
            selection: SelectionGlobals::new(display),
            keyboard: KeyboardGlobals::new(display),
            session: SessionGlobals::new(display),
            activation: ActivationGlobals::new(display),
            pointer: PointerGlobals::new(display),
            scale: ScaleGlobals::new(display),
            timing: TimingGlobals::new(display),
            color: ColorGlobals::new(display),
        }
    }
}
