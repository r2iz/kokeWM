// SPDX-License-Identifier: GPL-3.0-or-later
//! The TTY session serving its leases: when the connectors are split, when the leases are
//! served, and what their CRTCs coming and going means for the heads.

use std::collections::BTreeSet;

use super::{Desktop, LeaseRules, Served};
use crate::app::profiles::OutputWishes;
use crate::app::tty::TtyApp;
use crate::app::tty::outputs::{HeadFacts, TtyHeads};
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::lease::LeaseKms as _;
use crate::backend::tty::seat::VtSwitch;
use crate::output::drm::ScanoutChain;

/// Whether one of the monitors `left` would show the desktop as `wishes` have it, with no other.
pub(in crate::app::tty) fn shows_desktop(wishes: &OutputWishes, left: &[HeadFacts]) -> bool {
    wishes.desired(TtyHeads::new(left).heads()).has_a_desktop()
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// What of the connectors `read` is left to the desktop.
    pub(in crate::app::tty) fn left_to_desktop(&mut self, read: Vec<HeadFacts>) -> Vec<HeadFacts> {
        let rules = LeaseRules {
            chosen: self.hotplug.chosen(),
            listed: &self.runtime.state().config().lease.connectors,
            claimed: &|identity| self.wishes.claims(identity),
            shows_desktop: &|left| shows_desktop(&self.wishes, left),
        };
        self.leases.connectors_read(read, rules)
    }

    /// `config.toml` or `outputs.toml` was read again: the connectors that are the desktop's
    /// now, or no longer, come and go as plugged in and unplugged ones do.
    pub(in crate::app::tty) fn follow_lease_rules(&mut self) {
        let rules = LeaseRules {
            chosen: self.hotplug.chosen(),
            listed: &self.runtime.state().config().lease.connectors,
            claimed: &|identity| self.wishes.claims(identity),
            shows_desktop: &|left| shows_desktop(&self.wishes, left),
        };
        if let Some(left) = self.leases.rules_read(rules) {
            self.report_heads(&left);
        }
    }

    /// Serves the leases (each iteration). The monitors no CRTC was left for are driven once a
    /// lease freed one, as far as the CRTCs go, and so is what `outputs.toml` asked meanwhile.
    pub(in crate::app::tty) fn serve_leases(&mut self) {
        let active = self.session.is_active() && !self.stop.is_stopping();
        let idle = self.leases.is_idle(self.runtime.state_mut());
        let freed = !idle && self.serve_leases_while(active).freed;
        if !active {
            return;
        }
        if freed {
            self.retry.anew();
        }
        // The leases a pause ended freed their CRTCs with the activation.
        if self.reload_waits_for_lease && (freed || self.kms.leased_crtcs().is_empty()) {
            self.reload_outputs();
            self.follow_lease_rules();
        }
        if freed && self.shown != self.desired {
            self.configure_wanted(self.desired.clone());
            self.lay_out_heads();
        }
    }

    /// The session is about to be paused: every lease is over, and nothing is on offer until
    /// it is active again.
    pub(in crate::app::tty) fn pause_leases(&mut self) {
        self.serve_leases_while(false);
    }

    fn serve_leases_while(&mut self, active: bool) -> Served {
        let now = self.runtime.now();
        let configured = self.configured.heads().iter().map(|head| head.id.0);
        let driven = self.heads.iter().map(|(_, h)| h.connector);
        let heads: BTreeSet<u32> = configured.chain(driven).collect();
        let crtcs: BTreeSet<u32> = self.heads.iter().map(|(_, h)| h.crtc).collect();
        let desktop = Desktop {
            active,
            heads: &heads,
            crtcs: &crtcs,
            now,
        };
        let served = self
            .leases
            .serve(self.runtime.state_mut(), &mut self.kms, desktop);
        if served != Served::default() {
            // What the device can still show changed, as when a connector came or went.
            self.kms_order.hotplugged();
        }
        served
    }
}
