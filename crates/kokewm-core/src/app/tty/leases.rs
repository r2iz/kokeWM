// SPDX-License-Identifier: GPL-3.0-or-later
//! The connectors the TTY mode sets aside for clients to drive themselves (drm-lease-v1;
//! ADR-044): a wired VR headset's, which is never a head of the desktop, and those
//! `config.toml`'s `[lease] connectors` lists.
//!
//! The connectors are split as they are read, before anything of the desktop sees them: one
//! set aside is no head for the configurator, the hotplug, `outputs.toml`, the policy or the
//! output-management clients. One set aside while it is a head goes the way of an unplugged
//! one, and is offered once it is a head no more.
//!
//! - The lease device's global is listed while a connector is set aside that is no head,
//!   leased or not: a global with nothing behind it crashes SteamVR's compositor.
//! - A lease takes its connectors, a CRTC for each that no head and no other lease has, and
//!   those CRTCs' planes. It is refused with a WARN that says why.
//! - A lease ends when its client gives it up or closes its fd, when one of its connectors is
//!   unplugged, shows another monitor or becomes the desktop's, and when the session is
//!   paused: the kernel lets a lessee do nothing while its lessor is not the DRM master, and
//!   the lease itself may be revoked only by the next activation (`KmsSession::activate`).
//! - What KMS cannot end now stays leased out for the desktop, and is ended later.

mod session;

pub(super) use session::shows_desktop;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use koke_time::MonoTime;
use smithay::reexports::wayland_server::backend::GlobalId;

use super::outputs::{HeadFacts, assign_crtcs};
use crate::app::State;
use crate::backend::tty::lease::{LeaseError, LeaseHead, LeaseKms, LeaseNumber};
use crate::output::configure::{HeadId, HeadIdentity};
use crate::protocols::drm_lease::{DrmLeaseHandler as _, LeaseAsk, LeaseId, Offer};

/// How long after the device refused something it is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(1);
/// How often the end of the session tries to end a lease: there is no later. The device waits
/// a little for the lessee's last frame each time.
const LAST_TRIES: u32 = 10;

/// What sets a connector aside, or keeps it the desktop's.
#[derive(Copy, Clone)]
pub(super) struct LeaseRules<'a> {
    /// `--connector`: the desktop's whatever else is said.
    pub(super) chosen: Option<&'a str>,
    /// `[lease] connectors`.
    pub(super) listed: &'a [String],
    /// Whether `outputs.toml` turns the monitor on by name
    /// ([`Profiles::claims`](crate::app::profiles::Profiles::claims)).
    pub(super) claimed: &'a dyn Fn(&HeadIdentity) -> bool,
    /// Whether one of the connected monitors would show the desktop if they were all there is:
    /// one that is off does not, nor does a mirror that is black without its source.
    pub(super) shows_desktop: &'a dyn Fn(&[HeadFacts]) -> bool,
}

impl LeaseRules<'_> {
    /// Whether the connector of `facts` is set aside.
    fn set_aside(&self, facts: &HeadFacts) -> bool {
        let connector = &facts.connector;
        if self.chosen == Some(connector.name.as_str()) {
            return false;
        }
        self.listed.contains(&connector.name)
            || (connector.non_desktop && !(self.claimed)(&facts.identity))
    }

    /// Whether they leave a monitor of `facts` that would show the desktop.
    fn leave_a_desktop(&self, facts: &[HeadFacts]) -> bool {
        let left = (facts.iter()).filter(|f| f.connector.connected && !self.set_aside(f));
        (self.shows_desktop)(&left.cloned().collect::<Vec<_>>())
    }
}

/// What the desktop does with the device while the leases are served.
#[derive(Copy, Clone, Debug)]
pub(super) struct Desktop<'a> {
    /// The session is active (this process is the DRM master).
    pub(super) active: bool,
    /// The connectors that are its heads, driven or not.
    pub(super) heads: &'a BTreeSet<u32>,
    /// The CRTCs of the heads driven, powered off or not.
    pub(super) crtcs: &'a BTreeSet<u32>,
    pub(super) now: MonoTime,
}

/// What serving the leases changed for the desktop.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Served {
    /// A lease took a CRTC.
    pub(super) took: bool,
    /// A lease's CRTC is free again.
    pub(super) freed: bool,
}

/// A lease a client has.
#[derive(Debug)]
struct Held {
    number: LeaseNumber,
    heads: Vec<HeadFacts>,
}

/// Something asked of the device: at once, and [`ASK_AGAIN`] after each refusal.
#[derive(Debug, Default)]
struct Asking {
    /// When it is asked again after the refusals so far; `None` before any.
    again: Option<MonoTime>,
}

impl Asking {
    fn is_due(&self, now: MonoTime) -> bool {
        self.again.is_none_or(|at| at <= now)
    }

    /// The device refused it. Whether that is the first refusal, the one to tell.
    fn refused(&mut self, now: MonoTime) -> bool {
        self.again
            .replace(now.checked_add(ASK_AGAIN).unwrap_or(now))
            .is_none()
    }

    /// The device did it, or there is nothing to ask any more.
    fn settled(&mut self) {
        self.again = None;
    }
}

/// The connectors set aside, and the leases of them.
#[derive(Debug)]
pub(super) struct Leases {
    /// Every connector as it was last read.
    read: Vec<HeadFacts>,
    /// `[lease] connectors`, and what of it applies ([`Self::judge`]).
    listed: Vec<String>,
    applied: Vec<String>,
    /// The desktop had no monitor to light as the list was judged, with it or without it.
    judged_without_monitor: bool,
    /// The connected connectors set aside.
    aside: Vec<HeadFacts>,
    held: BTreeMap<LeaseId, Held>,
    /// The connectors of the leases that are over for their clients, and that KMS has still
    /// to end.
    ending: BTreeMap<LeaseNumber, Vec<u32>>,
    /// The device changed since its leases were last listed: a client may have closed one.
    changed: bool,
    /// To end the leases of `ending`.
    end: Asking,
    /// To list the leases that live.
    list: Asking,
    /// To open the device for the clients that bound the global.
    open: Asking,
    /// The globals listed no longer, and when each is destroyed, in order.
    lingering: Vec<(MonoTime, GlobalId)>,
    linger: Duration,
}

impl Leases {
    /// Splits the connectors `read` at the start as `rules` say: the leases, and what is left
    /// to the desktop. A global listed no longer is destroyed after `linger`.
    pub(super) fn new(
        read: Vec<HeadFacts>,
        rules: LeaseRules<'_>,
        linger: Duration,
    ) -> (Self, Vec<HeadFacts>) {
        let mut leases = Self {
            listed: Vec::new(),
            applied: Vec::new(),
            judged_without_monitor: false,
            read: Vec::new(),
            aside: Vec::new(),
            held: BTreeMap::new(),
            ending: BTreeMap::new(),
            changed: false,
            end: Asking::default(),
            list: Asking::default(),
            open: Asking::default(),
            lingering: Vec::new(),
            linger,
        };
        tell_unknown(&read, rules.listed);
        leases.judge(&read, rules);
        let left = leases.split(read, rules);
        (leases, left)
    }

    /// The device says that something of it changed; so it does when a client closes the fd of
    /// its lease.
    pub(super) fn device_changed(&mut self) {
        self.changed = true;
    }

    /// The connectors were `read` again: what is left of them to the desktop. A list judged
    /// without a monitor is judged again: it may be the one that came that the list takes.
    pub(super) fn connectors_read(
        &mut self,
        read: Vec<HeadFacts>,
        rules: LeaseRules<'_>,
    ) -> Vec<HeadFacts> {
        if self.judged_without_monitor {
            self.judge(&read, rules);
        }
        self.split(read, rules)
    }

    /// The configuration or `outputs.toml` was read again: what is left to the desktop now,
    /// if that is not what it was. A list that was ignored, or judged without a monitor, is
    /// judged again; one that applies stays so.
    pub(super) fn rules_read(&mut self, rules: LeaseRules<'_>) -> Option<Vec<HeadFacts>> {
        let read = std::mem::take(&mut self.read);
        let settled = self.applied == self.listed && !self.judged_without_monitor;
        if self.listed != rules.listed || !settled {
            tell_unknown(&read, rules.listed);
            self.judge(&read, rules);
        }
        let connectors =
            |aside: &[HeadFacts]| -> Vec<u32> { aside.iter().map(|f| f.connector.id).collect() };
        let was = connectors(&self.aside);
        let left = self.split(read, rules);
        (connectors(&self.aside) != was).then_some(left)
    }

    /// Decides what of `[lease] connectors` applies to the connectors `read`: all of it, or
    /// none, with a WARN, where it alone would leave no monitor to show the desktop.
    fn judge(&mut self, read: &[HeadFacts], rules: LeaseRules<'_>) {
        let without = LeaseRules {
            listed: &[],
            ..rules
        };
        let leaves_one = rules.leave_a_desktop(read);
        self.judged_without_monitor = !leaves_one && !without.leave_a_desktop(read);
        self.listed = rules.listed.to_vec();
        self.applied = if leaves_one || self.judged_without_monitor {
            self.listed.clone()
        } else {
            tracing::warn!(
                listed = ?rules.listed,
                "[lease] connectors would leave the desktop without a monitor; it is ignored"
            );
            Vec::new()
        };
    }

    fn split(&mut self, read: Vec<HeadFacts>, rules: LeaseRules<'_>) -> Vec<HeadFacts> {
        let rules = LeaseRules {
            listed: &self.applied,
            ..rules
        };
        let (aside, left): (Vec<_>, Vec<_>) =
            read.iter().cloned().partition(|f| rules.set_aside(f));
        self.read = read;
        let was = std::mem::take(&mut self.aside);
        self.aside = aside
            .into_iter()
            .filter(|f| f.connector.connected)
            .collect();
        for f in &self.aside {
            if !was.iter().any(|w| w.connector.id == f.connector.id) {
                tracing::info!(
                    connector = %f.connector.name,
                    make = %f.identity.make,
                    model = %f.identity.model,
                    non_desktop = f.connector.non_desktop,
                    "the connector is set aside for clients to lease"
                );
            }
        }
        left
    }

    /// Whether there is nothing to serve. What is to be asked again is served until it is
    /// settled, also once no one needs it any more: its time stays the deadline until then.
    pub(super) fn is_idle(&self, state: &mut State) -> bool {
        let settled = [&self.end, &self.list, &self.open]
            .iter()
            .all(|asking| asking.again.is_none());
        settled
            && self.aside.is_empty()
            && self.held.is_empty()
            && self.ending.is_empty()
            && !state.drm_leases().is_listed()
            && !state.drm_leases().has_work()
    }

    /// Ends the leases that are over, answers those asked for, and tells the clients what is
    /// on offer now. While the session is not active nothing is leased, and nothing is on
    /// offer.
    pub(super) fn serve<K: LeaseKms>(
        &mut self,
        state: &mut State,
        kms: &mut K,
        desktop: Desktop<'_>,
    ) -> Served {
        let mut served = Served::default();
        let over = self.over_now(state, kms, desktop);
        if over || (desktop.active && self.end.is_due(desktop.now)) {
            served.freed = self.end_over(kms, desktop.now);
        }
        if !desktop.active {
            // All of it is asked again at once when the session is active.
            for asking in [&mut self.end, &mut self.list, &mut self.open] {
                asking.settled();
            }
        }
        for ask in state.drm_leases().take_asks() {
            if self.lease(state, kms, desktop, &ask) {
                served.took = true;
            } else {
                state.drm_leases().finish(ask.id);
            }
        }
        let offers = if desktop.active {
            self.on_offer(desktop.heads).map(offer).collect()
        } else {
            Vec::new()
        };
        state.offer_leases(offers);
        let to_lease = |f: &HeadFacts| !desktop.heads.contains(&f.connector.id);
        if let Some(global) = state.list_lease_device(self.aside.iter().any(to_lease))
            && let Some(due) = desktop.now.checked_add(self.linger)
        {
            self.lingering.push((due, global));
        }
        if desktop.active && self.open.is_due(desktop.now) {
            match state.greet_lease_clients(|| kms.open_viewer()) {
                Ok(()) => self.open.settled(),
                Err(e) if self.open.refused(desktop.now) => tracing::warn!(
                    %e,
                    "the KMS device cannot be opened for a client that may lease; trying again"
                ),
                Err(_) => {}
            }
        }
        served
    }

    /// Takes the leases that are over from their clients, for [`Self::end_over`]. Whether
    /// there was one.
    fn over_now<K: LeaseKms>(
        &mut self,
        state: &mut State,
        kms: &K,
        Desktop { active, now, .. }: Desktop<'_>,
    ) -> bool {
        let given_up = state.drm_leases().take_ended();
        let living = active.then(|| self.living(kms, now)).flatten();
        let aside = &self.aside;
        let stays = |head: &HeadFacts| {
            aside
                .iter()
                .any(|f| f.connector.id == head.connector.id && f.shows_same_monitor(head))
        };
        let over: Vec<(LeaseId, &'static str)> = self
            .held
            .iter()
            .filter_map(|(&id, held)| {
                let why = if given_up.contains(&id) {
                    "its client gave it up"
                } else if living.as_ref().is_some_and(|l| !l.contains(&held.number)) {
                    "its client closed it"
                } else if !active {
                    "the session is paused"
                } else if !held.heads.iter().all(stays) {
                    "a connector of it is no longer there to lease"
                } else {
                    return None;
                };
                Some((id, why))
            })
            .collect();
        for &(id, why) in &over {
            state.drm_leases().finish(id);
            if let Some(held) = self.held.remove(&id) {
                tracing::info!(
                    lease = held.number.0,
                    connectors = ?names(&held.heads),
                    why,
                    "a DRM lease is over"
                );
                let connectors = held.heads.iter().map(|f| f.connector.id).collect();
                self.ending.insert(held.number, connectors);
            }
        }
        !over.is_empty()
    }

    /// The leases that live, if one may have been closed since they were last listed.
    fn living<K: LeaseKms>(&mut self, kms: &K, now: MonoTime) -> Option<BTreeSet<LeaseNumber>> {
        if self.held.is_empty() {
            self.changed = false;
            self.list.settled();
        }
        if !self.changed || !self.list.is_due(now) {
            return None;
        }
        match kms.living_leases() {
            Ok(living) => {
                self.changed = false;
                self.list.settled();
                Some(living)
            }
            Err(e) => {
                if self.list.refused(now) {
                    tracing::warn!(%e, "the DRM leases cannot be listed; trying again");
                }
                None
            }
        }
    }

    /// Has KMS end the leases that are over. Whether it ended one.
    fn end_over<K: LeaseKms>(&mut self, kms: &mut K, now: MonoTime) -> bool {
        let before = self.ending.len();
        let mut refusals = Vec::new();
        self.ending.retain(|&number, _| {
            let ended = kms.end_lease(number);
            if ended.is_ok() {
                tracing::debug!(
                    lease = number.0,
                    "the DRM lease is ended; its CRTCs are off"
                );
            }
            ended.map_err(|e| refusals.push((number, e))).is_err()
        });
        if refusals.is_empty() {
            self.end.settled();
        } else if self.end.refused(now) {
            for (LeaseNumber(lease), e) in refusals {
                if matches!(e, LeaseError::NotMaster) {
                    tracing::debug!(lease, %e, "the DRM lease is ended once the session is active");
                } else {
                    tracing::warn!(lease, %e, "the DRM lease cannot be ended; trying again");
                }
            }
        }
        self.ending.len() < before
    }

    /// The connectors a client may lease now: those set aside that are none of the desktop's
    /// `heads` and that no lease has.
    fn on_offer(&self, heads: &BTreeSet<u32>) -> impl Iterator<Item = &HeadFacts> {
        let held = self.held.values().flat_map(|held| &held.heads);
        let leased: BTreeSet<u32> = held
            .map(|f| f.connector.id)
            .chain(self.ending.values().flatten().copied())
            .collect();
        self.aside.iter().filter(move |f| {
            let id = f.connector.id;
            !leased.contains(&id) && !heads.contains(&id)
        })
    }

    /// Makes the lease `ask` asks for. False, with a WARN that says why, when it is refused.
    fn lease<K: LeaseKms>(
        &mut self,
        state: &mut State,
        kms: &mut K,
        desktop: Desktop<'_>,
        ask: &LeaseAsk,
    ) -> bool {
        const REFUSED: &str = "a DRM lease is refused";
        if !desktop.active {
            tracing::warn!(asked = ?ask.connectors, "{REFUSED}: the session is paused");
            return false;
        }
        let heads: Vec<HeadFacts> = self
            .on_offer(desktop.heads)
            .filter(|f| ask.connectors.contains(&f.connector.id))
            .cloned()
            .collect();
        if heads.len() != ask.connectors.len() {
            tracing::warn!(
                asked = ?ask.connectors,
                on_offer = ?names(&heads),
                "{REFUSED}: a connector of it is no longer on offer"
            );
            return false;
        }
        let wants: Vec<(HeadId, Vec<u32>)> = heads
            .iter()
            .map(|f| (HeadId(f.connector.id), f.connector.possible_crtcs.clone()))
            .collect();
        let taken: BTreeSet<u32> = desktop.crtcs | &kms.leased_crtcs();
        let crtcs = match assign_crtcs(&wants, &taken) {
            Ok(crtcs) => crtcs,
            Err(HeadId(without)) => {
                tracing::warn!(
                    connectors = ?names(&heads),
                    without,
                    possible_crtcs = ?wants,
                    driven_crtcs = ?desktop.crtcs,
                    leased_crtcs = ?kms.leased_crtcs(),
                    "{REFUSED}: no CRTC is left for a connector; disable a monitor to free one"
                );
                return false;
            }
        };
        let asked: Vec<LeaseHead> = heads
            .iter()
            .zip(crtcs)
            .map(|(f, crtc)| LeaseHead {
                connector: f.connector.id,
                crtc,
            })
            .collect();
        let leased = match kms.lease(&asked) {
            Ok(leased) => leased,
            Err(e) => {
                tracing::warn!(connectors = ?names(&heads), ?asked, %e, "{REFUSED}");
                return false;
            }
        };
        tracing::info!(
            lease = leased.number.0,
            connectors = ?names(&heads),
            objects = ?leased.heads,
            "connectors are leased to a client"
        );
        state.drm_leases().grant(ask.id, leased.fd);
        let number = leased.number;
        self.held.insert(ask.id, Held { number, heads });
        true
    }

    /// Ends every lease, as the session ends.
    pub(super) fn end_all<K: LeaseKms>(&mut self, kms: &mut K, now: MonoTime) {
        for held in std::mem::take(&mut self.held).into_values() {
            self.ending.insert(held.number, Vec::new());
        }
        for _ in 0..LAST_TRIES {
            self.end_over(kms, now);
            if self.ending.is_empty() {
                break;
            }
        }
    }

    /// When a global is to be destroyed or something asked of the device again.
    pub(super) fn deadline(&self) -> Option<MonoTime> {
        let removal = self.lingering.first().map(|&(due, _)| due);
        [removal, self.end.again, self.list.again, self.open.again]
            .into_iter()
            .flatten()
            .min()
    }

    /// Destroys the globals whose time came by `now`.
    pub(super) fn remove_due_globals(&mut self, state: &State, now: MonoTime) {
        let due = self.lingering.partition_point(|(at, _)| *at <= now);
        for (_, global) in self.lingering.drain(..due) {
            state.display.remove_global::<State>(global);
        }
    }
}

/// A WARN for each name `listed` in `[lease] connectors` that none of the connectors `read` has.
fn tell_unknown(read: &[HeadFacts], listed: &[String]) {
    for name in listed {
        if !read.iter().any(|f| f.connector.name == *name) {
            tracing::warn!(%name, "[lease] connectors names no connector of the KMS device");
        }
    }
}

/// What the clients are told of the connector of `facts`.
fn offer(facts: &HeadFacts) -> Offer {
    let (name, monitor) = (&facts.connector.name, &facts.identity);
    let description = format!("{} {}", monitor.make, monitor.model);
    let description = description.trim();
    Offer {
        connector: facts.connector.id,
        name: name.clone(),
        description: if description.is_empty() {
            name.clone()
        } else {
            description.to_owned()
        },
    }
}

fn names(heads: &[HeadFacts]) -> Vec<&str> {
    heads.iter().map(|f| f.connector.name.as_str()).collect()
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
