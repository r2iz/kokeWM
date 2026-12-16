// SPDX-License-Identifier: GPL-3.0-or-later
//! The serials of the latest input events a client got, which its requests that need a user
//! action (`xdg_popup.grab`) must name (B6-04). `wl_data_device.start_drag` does not use
//! them: Smithay ties its serial to the pointer's implicit grab, whose press a second button
//! would move on from here (CP-M3-1a D2-3).
//!
//! Only the latest of each kind counts, without a time limit and whatever happened since: a
//! fast click's release reaches the client before its grab request, and Qt grabs a drop's
//! menu (KIO's Move Here) on the latest press it got, long before the drag. So a client
//! cannot use a serial it never got (made up, or another client's), but it can use its own
//! latest again.

use smithay::utils::Serial;

/// An input event a client got, of a kind its user-action requests may name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum UserAction {
    ButtonPress,
    KeyPress,
    /// Mutter takes a key's release too (a menu opened on a key's release).
    KeyRelease,
}

impl UserAction {
    /// A key's press or release.
    pub(crate) fn key(pressed: bool) -> Self {
        if pressed {
            Self::KeyPress
        } else {
            Self::KeyRelease
        }
    }
}

/// The serial of the latest event of each [`UserAction`] kind a client got.
#[derive(Debug, Default)]
pub(crate) struct UserSerials {
    button_press: Option<Serial>,
    key_press: Option<Serial>,
    key_release: Option<Serial>,
}

impl UserSerials {
    /// The client got `action`, numbered `serial`.
    pub(crate) fn note(&mut self, action: UserAction, serial: Serial) {
        let latest = match action {
            UserAction::ButtonPress => &mut self.button_press,
            UserAction::KeyPress => &mut self.key_press,
            UserAction::KeyRelease => &mut self.key_release,
        };
        *latest = Some(serial);
    }

    /// Whether `serial` numbers the latest event of one of the kinds the client got.
    pub(crate) fn knows(&self, serial: Serial) -> bool {
        [self.button_press, self.key_press, self.key_release].contains(&Some(serial))
    }
}

#[cfg(test)]
mod tests {
    use smithay::utils::Serial;

    use super::{UserAction, UserSerials};

    #[test]
    fn a_client_that_got_nothing_knows_no_serial() {
        assert!(!UserSerials::default().knows(Serial::from(0)));
    }

    #[test]
    fn the_latest_serial_of_each_kind_is_known() {
        let mut serials = UserSerials::default();
        serials.note(UserAction::ButtonPress, Serial::from(3));
        serials.note(UserAction::KeyPress, Serial::from(5));
        serials.note(UserAction::KeyRelease, Serial::from(6));

        assert!(serials.knows(Serial::from(3)));
        assert!(serials.knows(Serial::from(5)));
        assert!(serials.knows(Serial::from(6)));
        assert!(!serials.knows(Serial::from(4)));
    }

    #[test]
    fn a_later_event_of_a_kind_replaces_the_one_before() {
        let mut serials = UserSerials::default();
        serials.note(UserAction::ButtonPress, Serial::from(3));
        serials.note(UserAction::KeyPress, Serial::from(4));
        serials.note(UserAction::ButtonPress, Serial::from(7));

        assert!(!serials.knows(Serial::from(3)));
        assert!(serials.knows(Serial::from(4)), "another kind stays");
        assert!(serials.knows(Serial::from(7)));
    }
}
