// SPDX-License-Identifier: GPL-3.0-or-later
//! What a closed lid does to the laptop's own panel (ADR-049): with `[outputs]
//! panel_off_when_lid_closed` it goes off while another output shows the desktop, and comes
//! back once the lid opens, that output goes or the setting does. Its windows go and come as
//! those of a monitor that is unplugged. Whether the laptop sleeps is logind's to say.

use super::TtyApp;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::drm::ScanoutChain;

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// The end of an iteration: the heads follow the lid. While the session is paused they
    /// are not the session's, and libinput tells of no lid: the last word stands until the
    /// activation, which takes the devices back with their switches first.
    pub(super) fn follow_lid(&mut self) {
        if !self.session.is_active() || self.stop.is_stopping() {
            return;
        }
        let config = &self.runtime.state().config().outputs;
        let covers = config.panel_off_when_lid_closed && self.input.is_lid_closed();
        if self.wishes.cover_panels(covers) {
            tracing::info!(covers, "the lid covers the laptop's panel");
            self.want_connected_heads();
            if !covers {
                self.runtime.state_mut().user_activity();
            }
        }
    }
}
