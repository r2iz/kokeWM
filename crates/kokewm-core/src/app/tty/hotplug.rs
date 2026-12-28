// SPDX-License-Identifier: GPL-3.0-or-later
//! The hotplug of the TTY's heads (m2-plan 3.25, O4): the KMS device says its connectors may
//! have changed (udev, `backend::tty::udev`), or the session is active again; the app reads
//! the connectors and reports the connected ones to the debouncer (`output::hotplug`), which
//! lets each change through once it held. A head that went is turned off through the one
//! path of the outputs (its output leaves the state, whose windows go to the outputs left,
//! or wait in its place when none is), and the configurator's heads follow the connectors.
//! A head that came is wanted as the session wants it now (`outputs.toml`, read again, under
//! the command line and the changes made while running), and configured, leaving it off if
//! KMS refuses it; the policy brings the windows whose monitor it is home. A head whose
//! connector shows another monitor went and came. One whose connector reports other facts
//! of the same monitor (`HeadFacts::shows_same_monitor`: the desktop on another VT probed
//! it, and it lists other modes) neither went nor came: it keeps its output and global, and
//! is driven anew only if it no longer offers the mode wanted of it. A monitor with a serial
//! that moved to another connector takes its changes made while running and its power there
//! once the head it left went (`OutputWishes::followed`). Either way the connected heads are
//! laid out again as the session wants them (O2b's layout: no gap where a head went, no
//! overlap where one came), and the windows follow their outputs. The heads powered off
//! (DPMS) hold their disconnects (`output::hotplug`). While the session is paused
//! (another VT is shown), the changes that settle wait in the debouncer: KMS is not the
//! session's to touch then, and the activation reads the connectors again and carries them
//! out.

use std::time::Duration;

use koke_geom::Scale120;

use super::TtyApp;
use super::outputs::HeadFacts;
use super::outputs::configuration::OnRefusedTest;
use super::start::{self, SessionFlags};
use crate::app::profiles::{OutputSettings, OutputWishes};
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::error::TtyError;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::HeadId;
use crate::output::drm::ScanoutChain;
use crate::output::hotplug::{Debouncer, HeadChange, Settle};

/// Reads the connectors of the KMS device `K` now, with their monitors (`KmsDevice` on
/// hardware, a fake in tests).
pub(crate) type HeadScanner<K> = Box<dyn FnMut(&mut K) -> Result<Vec<HeadFacts>, TtyError>>;

/// How long the global of a head that went stays, disabled, before it is destroyed (m2-plan
/// 3.25).
pub(crate) const GLOBAL_LINGER: Duration = Duration::from_secs(5);

/// What the TTY mode's hotplug is started with.
pub(crate) struct HotplugParts<K> {
    pub(crate) scan: HeadScanner<K>,
    pub(crate) settle: Settle,
    /// How long the global of a head that went stays, disabled, before it is destroyed.
    pub(crate) global_linger: Duration,
}

impl<K> HotplugParts<K> {
    /// Hotplug through `scan`, with the plan's times.
    pub(crate) fn new(scan: HeadScanner<K>) -> Self {
        Self {
            scan,
            settle: Settle::DEFAULT,
            global_linger: GLOBAL_LINGER,
        }
    }
}

/// What the session's command line asks of the heads, kept for those that come later.
#[derive(Clone, Debug, Default)]
pub(crate) struct SessionWants {
    connector: Option<String>,
    scale: Option<Scale120>,
    hdr: bool,
}

impl SessionWants {
    /// What the session started with `flags` asks.
    pub(crate) fn new(flags: &SessionFlags<'_>) -> Self {
        Self {
            connector: flags.connector.map(str::to_owned),
            scale: flags.scale,
            hdr: flags.hdr,
        }
    }

    /// What the session's command line asks of the head of `facts`.
    fn settings(&self, facts: &HeadFacts) -> OutputSettings {
        let flags = SessionFlags {
            connector: self.connector.as_deref(),
            scale: self.scale,
            hdr: self.hdr,
        };
        start::session_settings(facts, &flags)
    }
}

/// The TTY's heads as hotplug changes them: the debouncer of the connected heads, the
/// device's order of the connectors, and what the session asks of a head that comes.
pub(crate) struct TtyHotplug<K> {
    scan: HeadScanner<K>,
    debouncer: Debouncer<HeadId, HeadFacts>,
    /// Every connector, in the device's order (the latest scan's).
    order: Vec<HeadId>,
    wants: SessionWants,
}

impl<K> TtyHotplug<K> {
    /// The hotplug of `parts`, whose app took the connected heads of `facts` at the start.
    pub(crate) fn new(parts: HotplugParts<K>, facts: &[HeadFacts], wants: SessionWants) -> Self {
        Self {
            scan: parts.scan,
            debouncer: Debouncer::new(parts.settle, as_reported(facts)),
            order: facts.iter().map(|f| HeadId(f.connector.id)).collect(),
            wants,
        }
    }

    /// The connector `--connector` names, if it was given.
    pub(super) fn chosen(&self) -> Option<&str> {
        self.wants.connector.as_deref()
    }

    /// The connected heads as the app took them, in the device's order.
    fn connected(&self) -> Vec<HeadFacts> {
        let applied: Vec<(HeadId, &HeadFacts)> = self.debouncer.applied().collect();
        let known = self
            .order
            .iter()
            .filter_map(|head| applied.iter().find(|(id, _)| id == head));
        let unknown = applied.iter().filter(|(id, _)| !self.order.contains(id));
        known
            .chain(unknown)
            .map(|(_, facts)| (*facts).clone())
            .collect()
    }
}

/// The connected heads of `facts` as the debouncer compares them: without the CRTC each
/// connector is on, which is the start's (`TtyHeads`) or kokeWM's own.
fn as_reported(facts: &[HeadFacts]) -> Vec<(HeadId, HeadFacts)> {
    facts
        .iter()
        .filter(|f| f.connector.connected)
        .map(|f| {
            let mut f = f.clone();
            f.connector.current_crtc = None;
            (HeadId(f.connector.id), f)
        })
        .collect()
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// The KMS device says its connectors may have changed (`backend::tty::udev`).
    pub(super) fn on_connectors_changed(&mut self) {
        self.scan_heads();
    }

    /// Reads the connectors and reports the connected ones to the debouncer (a WARN when
    /// they cannot be read).
    pub(super) fn scan_heads(&mut self) {
        self.leases.device_changed();
        match (self.hotplug.scan)(&mut self.kms) {
            Ok(read) => {
                let facts = self.left_to_desktop(read);
                self.report_heads(&facts);
            }
            Err(e) => tracing::warn!(%e, "the connectors cannot be read"),
        }
        self.arm_hotplug();
    }

    /// Reports the connectors that are the desktop's, as they are now, to the debouncer.
    pub(super) fn report_heads(&mut self, facts: &[HeadFacts]) {
        let now = self.runtime.now();
        self.hotplug.order = facts.iter().map(|f| HeadId(f.connector.id)).collect();
        self.hotplug.debouncer.report(as_reported(facts), now);
    }

    /// The hotplug's timer fired: the globals of the heads let go whose time came are
    /// destroyed, and the changes of the heads that settled are carried out (not while
    /// stopping, nor while the session is paused: KMS is not the session's then, and the
    /// changes wait in the debouncer until the activation).
    pub(super) fn on_hotplug_timer(&mut self) {
        self.hotplug_timer.fired();
        let now = self.runtime.now();
        self.heads.remove_due_globals(now);
        self.leases.remove_due_globals(self.runtime.state(), now);
        if self.settles_hotplug() {
            let changes = self.hotplug.debouncer.settle(now);
            self.heads_changed(&changes);
        }
        self.arm_hotplug();
    }

    /// Whether the changes of the heads that settled are carried out now: not while stopping
    /// or while the session is paused.
    fn settles_hotplug(&self) -> bool {
        !self.stop.is_stopping() && self.session.is_active()
    }

    /// Arms the hotplug's timer at the debouncer's deadline (none while stopping or paused),
    /// the next destruction of a global or the leases' deadline, whichever comes first. The
    /// debouncer first learns which heads are powered off (DPMS, `power`: off or turning off;
    /// a head not driven counts as on).
    pub(super) fn arm_hotplug(&mut self) {
        let now = self.runtime.now();
        let powers: Vec<(HeadId, bool)> = self
            .configured
            .heads()
            .iter()
            .map(|head| {
                let on = self.heads.get(head.id).is_none() || self.head_on(head.id);
                (head.id, on)
            })
            .collect();
        for (head, on) in powers {
            self.hotplug.debouncer.set_powered(head, on, now);
        }
        let settles = self
            .settles_hotplug()
            .then(|| self.hotplug.debouncer.deadline())
            .flatten();
        let deadline = [
            settles,
            self.heads.next_global_removal(),
            self.leases.deadline(),
        ]
        .into_iter()
        .flatten()
        .min();
        self.arm(|app| &mut app.hotplug_timer, deadline);
    }

    /// Carries out the changes of the heads that settled (see the module documentation).
    fn heads_changed(&mut self, changes: &[HeadChange<HeadId, HeadFacts>]) {
        if changes.is_empty() {
            return;
        }
        self.kms_order.hotplugged();
        let mut gone = Vec::new();
        let mut came = Vec::new();
        for change in changes {
            let (HeadChange::Removed(id) | HeadChange::Added(id, _) | HeadChange::Changed(id, _)) =
                change;
            self.auto_hdr.forget(*id);
            match change {
                HeadChange::Removed(head) => {
                    tracing::info!(connector = head.0, "head disconnected");
                    gone.push(*head);
                }
                HeadChange::Added(head, facts) => {
                    log_connected(facts, "head connected");
                    came.push(*head);
                }
                HeadChange::Changed(head, facts)
                    if self
                        .heads
                        .facts(*head)
                        .is_some_and(|was| was.shows_same_monitor(facts)) =>
                {
                    log_connected(
                        facts,
                        "the head's connector reports other facts of the same monitor",
                    );
                }
                HeadChange::Changed(head, facts) => {
                    log_connected(facts, "head connected with another monitor");
                    gone.push(*head);
                    came.push(*head);
                }
            }
        }
        for &head in &gone {
            if let Some(id) = self.identity_of(head) {
                self.wishes.forget_auto_hdr(&id);
            }
        }
        self.turn_gone_heads_off(&gone);
        let facts = self.hotplug.connected();
        self.configured.follow(&facts);
        self.heads.follow(&facts);
        if !came.is_empty() {
            self.wishes = self.wishes_with_heads_that_came(&facts, &came);
        }
        self.wishes = self.wishes.followed(self.configured.heads());
        self.follow_corrections();
        self.want_connected_heads();
        self.light.look_again();
    }

    /// Turns the heads of `gone` off (those driven), and wants them no more.
    fn turn_gone_heads_off(&mut self, gone: &[HeadId]) {
        if gone.is_empty() {
            return;
        }
        let mut target = self.shown.clone();
        for &head in gone {
            target.remove(head);
            self.desired.remove(head);
        }
        let desired = self.desired.clone();
        match self.configure_heads(&target, &desired, OnRefusedTest::HeadByHead) {
            Ok(configured) => self.shown = configured.shown,
            Err(e) => tracing::error!(%e, "the heads that went cannot be turned off"),
        }
    }

    /// The wishes with `outputs.toml` read again (a WARN when it cannot be read) and the
    /// session's command line for the heads of `came` (connected ones of `facts`); the
    /// changes made while running are kept.
    fn wishes_with_heads_that_came(&self, facts: &[HeadFacts], came: &[HeadId]) -> OutputWishes {
        let mut wishes = match self.wishes.reloaded() {
            Ok(Some(wishes)) => wishes,
            Ok(None) => self.wishes.clone(),
            Err(e) => {
                tracing::warn!(%e, "{}", start::UNREADABLE);
                self.wishes.clone()
            }
        };
        for f in facts
            .iter()
            .filter(|f| came.contains(&HeadId(f.connector.id)))
        {
            wishes.change_session(&f.identity, self.hotplug.wants.settings(f));
        }
        wishes
    }

    /// Wants the connected heads as the session wants them now, laid out together (without
    /// gaps or overlaps: the heads there before move when one between them went or one came
    /// where they are), and configures them (a head KMS refuses stays off, with a WARN). The
    /// outputs that moved are laid out again, their windows with them.
    pub(super) fn want_connected_heads(&mut self) {
        let desired = self.wanted(&self.wishes, &self.shown);
        self.desired = desired.clone();
        self.configure_wanted(desired);
        self.lay_out_heads();
    }
}

/// Logs a head that came (or changed), and its monitor.
fn log_connected(facts: &HeadFacts, message: &str) {
    let identity = &facts.identity;
    tracing::info!(
        connector = %facts.connector.name,
        make = %identity.make,
        model = %identity.model,
        "{message}"
    );
}
