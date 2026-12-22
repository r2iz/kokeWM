// SPDX-License-Identifier: GPL-3.0-or-later
//! Who holds which grant. One prompt is shown at a time; each connection's grants end alone.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use koke_time::MonoTime;

use crate::{input::OutputId, wm::WindowId};

pub(super) const REQUEST_TTL: Duration = Duration::from_secs(30);
pub(super) const LEASE_TTL: Duration = Duration::from_secs(300);
pub(super) const SHOW_TTL: Duration = Duration::from_secs(5);
/// How long an app has to take the devices of a seat it may not know yet.
const SEAT_WAIT: Duration = Duration::from_millis(500);
/// How long a prompt is on screen before Allow takes a click, so that a double-click already
/// in progress cannot accept it.
const ALLOW_GUARD: Duration = Duration::from_millis(500);
const QUEUE_TTL: Duration = Duration::from_secs(120);
const REFUSAL_PAUSE: Duration = Duration::from_secs(3);
const MAX_PER_ACCESS: usize = 8;
/// The panel has to show a row for each on every output.
const MAX_ACTIVE: usize = 16;
const MAX_ENDED: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Desktop,
    Window(WindowId),
}

impl Scope {
    pub(super) fn overlaps(self, other: Self) -> bool {
        self == other || self == Self::Desktop || other == Self::Desktop
    }
}

/// Whose devices input comes from. A seat of the agents' own is seen by every client from then
/// on, so it is made only when asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SeatMode {
    #[default]
    Existing,
    Separate,
}

/// What a grant permits. Input is exclusive; the screen can be shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Input(SeatMode),
    Screen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AccessKind {
    Input,
    Screen,
}

impl Access {
    pub(crate) fn kind(self) -> AccessKind {
        match self {
            Self::Input(_) => AccessKind::Input,
            Self::Screen => AccessKind::Screen,
        }
    }

    pub(crate) fn seat(self) -> Option<SeatMode> {
        match self {
            Self::Input(seat) => Some(seat),
            Self::Screen => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Grant {
    /// Public, never reused. The epoch is the secret that authorizes operations.
    pub(crate) id: u64,
    pub(crate) peer: u64,
    pub(crate) label: String,
    pub(crate) scope: Scope,
    pub(crate) access: Access,
    /// It was asked for with a separate seat and has the user's.
    pub(crate) fallback: bool,
    pub(crate) epoch: u64,
    /// As in [`Bid`].
    pub(crate) sole: bool,
}

/// What a request asks for: all that decides which grants its approval ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Bid {
    pub(crate) peer: u64,
    pub(crate) scope: Scope,
    pub(crate) access: Access,
    /// A version 1 connection holds a single grant.
    pub(crate) sole: bool,
}

impl Grant {
    pub(crate) fn bid(&self) -> Bid {
        Bid {
            peer: self.peer,
            scope: self.scope,
            access: self.access,
            sole: self.sole,
        }
    }

    /// Whether approving `next` ends this grant.
    pub(crate) fn ended_by(&self, next: Bid) -> bool {
        if self.access.kind() != next.access.kind() {
            return false;
        }
        (self.peer == next.peer && (next.sole || self.scope == next.scope))
            || (self.controls() && self.scope.overlaps(next.scope))
    }

    pub(crate) fn controls(&self) -> bool {
        self.access.kind() == AccessKind::Input
    }

    /// Whether it falls back to the user's seat if its app does not take a separate one.
    pub(super) fn may_fall_back(&self) -> bool {
        self.access == Access::Input(SeatMode::Separate) && matches!(self.scope, Scope::Window(_))
    }

    fn set_access(&mut self, access: Access, pid: u32) {
        let device = match access {
            Access::Input(SeatMode::Existing) => "existing seat",
            Access::Input(SeatMode::Separate) => "separate seat",
            Access::Screen => "view screen",
        };
        self.access = access;
        self.label = format!("Agent #{} · PID {pid} · {device}", self.peer);
    }
}

/// Why a request or grant ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ending {
    Denied,
    TakenBack,
    Returned,
    Expired,
    Unanswered,
    /// Another grant for the same target was allowed.
    Replaced,
    /// The prompt no longer said what its approval would do.
    PromptOutdated,
    TargetUnavailable,
    WindowClosed,
    SeatUnavailable,
    /// The app has the devices of no seat it could be given.
    SeatUnsupported,
    DisplayUnavailable,
    Disconnected,
    TurnedOff,
}

impl Ending {
    /// The word its connection reads.
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Denied => "denied",
            Self::TakenBack | Self::TurnedOff => "taken_back",
            Self::Returned | Self::Disconnected => "returned",
            Self::Expired => "expired",
            Self::Unanswered => "unanswered",
            Self::Replaced => "replaced",
            Self::PromptOutdated => "prompt_outdated",
            Self::TargetUnavailable | Self::WindowClosed => "target_unavailable",
            Self::SeatUnavailable => "seat_unavailable",
            Self::SeatUnsupported => "seat_unsupported",
            Self::DisplayUnavailable => "display_unavailable",
        }
    }

    /// What the panel tells the user once a grant ended so: `Words.Notice` in
    /// panel/Koke.AgentPanel/Consent/Words.cs has each in Japanese.
    fn notice(self) -> &'static str {
        match self {
            // The other four end requests, or a grant as another starts, and tell nothing.
            Self::TakenBack
            | Self::Denied
            | Self::Unanswered
            | Self::Replaced
            | Self::PromptOutdated => "Control returned",
            Self::Returned => "Agent returned control",
            Self::Expired => "Access expired",
            Self::TargetUnavailable => "Target unavailable",
            Self::WindowClosed => "Window closed",
            Self::SeatUnavailable | Self::SeatUnsupported => "Agent seat unavailable",
            Self::DisplayUnavailable => "Display unavailable",
            Self::Disconnected => "Agent disconnected",
            Self::TurnedOff => "Agent control turned off",
        }
    }
}

/// The time left of a request or grant as the panel shows it, rounded up. It only changes in
/// steps, so that a panel that shows it is not drawn anew at each tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Remaining {
    pub(crate) secs: u32,
    pub(crate) total: u32,
}

impl Remaining {
    pub(super) fn new(now: MonoTime, until: MonoTime, span: Duration) -> Self {
        let left = until.saturating_duration_since(now);
        let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        let step = if secs > 60 { 10 } else { 1 };
        let total = span.as_secs();
        let secs = secs.next_multiple_of(step).clamp(1, total.max(1));
        Self {
            secs: secs as u32,
            total: total as u32,
        }
    }

    /// The part of the whole time that is left, 0 to 1.
    pub(crate) fn fraction(self) -> f64 {
        f64::from(self.secs) / f64::from(self.total.max(1))
    }
}

#[derive(Debug)]
pub(super) struct Lease {
    pub(super) grant: Grant,
    pub(super) expires: MonoTime,
    /// Until when it may take to be on screen and have its devices; `None` once it has.
    pub(super) awaiting: Option<MonoTime>,
    /// Until when its app may take the devices of a separate seat.
    pub(super) seat_until: MonoTime,
}

#[derive(Debug)]
pub(super) struct Peer {
    pub(super) pid: u32,
    /// Of version 2 only, and set before the first request.
    pub(super) name: Option<super::AgentName>,
    pub(super) v2: bool,
    /// Counts the changes of this connection's own requests and grants.
    pub(super) revision: u64,
    /// The last of them that ended, the oldest first.
    pub(super) ended: VecDeque<(u64, Ending)>,
}

/// Who consents to a request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Authority {
    /// The user, with a physical click on the presented panel.
    #[default]
    Physical,
    /// Whoever owns the dedicated session: a request is its own consent.
    Owner,
}

#[derive(Debug, Default)]
pub(crate) struct Control {
    /// Set once at the start of a session made for agents.
    pub(super) dedicated: Option<Authority>,
    pub(super) no_presentation: bool,
    pub(super) allow_from: Option<MonoTime>,
    pub(super) quiet_until: Option<MonoTime>,
    next_peer: u64,
    next_grant: u64,
    pub(super) peers: BTreeMap<u64, Peer>,
    pub(super) revision: u64,
    pub(super) pending: Option<(Grant, MonoTime)>,
    pub(super) queue: VecDeque<(Grant, MonoTime)>,
    pub(super) active: BTreeMap<u64, Lease>,
    pub(super) notice: Option<(String, MonoTime)>,
    pub(super) outputs: u64,
    pub(super) visible: BTreeSet<OutputId>,
    pub(super) retired: Vec<Grant>,
    pub(super) waits: super::waits::Waits,
    /// The looks a redraw was last asked for.
    pub(super) face: super::Face,
}

pub(super) fn deadline(now: MonoTime, ttl: Duration) -> MonoTime {
    now.checked_add(ttl).unwrap_or(now)
}

impl Control {
    pub(super) fn connect(&mut self, pid: u32) -> Option<u64> {
        if self.peers.len() >= 16 {
            return None;
        }
        self.next_peer = self.next_peer.checked_add(1)?;
        self.peers.insert(
            self.next_peer,
            Peer {
                pid,
                name: None,
                v2: false,
                revision: 0,
                ended: VecDeque::new(),
            },
        );
        Some(self.next_peer)
    }

    /// Several grants and screen access need the version 2 messages that name them.
    pub(super) fn upgrade(&mut self, peer: u64) -> Result<(), &'static str> {
        if self.has_grant(peer) {
            return Err("hello must come first");
        }
        let peer = self.peers.get_mut(&peer).ok_or("unknown peer")?;
        if std::mem::replace(&mut peer.v2, true) {
            return Err("hello must come first");
        }
        Ok(())
    }

    pub(super) fn has_grant(&self, peer: u64) -> bool {
        self.requested(peer).is_some() || self.active.values().any(|l| l.grant.peer == peer)
    }

    /// Whether anyone holds a grant or asked for one.
    pub(super) fn holds_any(&self) -> bool {
        !self.active.is_empty() || self.pending.is_some() || !self.queue.is_empty()
    }

    pub(super) fn authority(&self) -> Authority {
        self.dedicated.unwrap_or_default()
    }

    /// Whether someone controls, or already asked to control, part of `scope`.
    pub(super) fn claimed(&self, scope: Scope) -> bool {
        let requests = self.pending.iter().chain(&self.queue).map(|(g, _)| g);
        (self.active.values().map(|l| &l.grant))
            .chain(requests)
            .any(|g| g.controls() && g.scope.overlaps(scope))
    }

    /// The grants that approving `bid` ends.
    pub(super) fn ends(&self, bid: Bid) -> impl Fn(u64) -> bool + '_ {
        move |id| (self.active.get(&id)).is_some_and(|l| l.grant.ended_by(bid))
    }

    /// The connection's request, whether shown or still queued.
    pub(super) fn requested(&self, peer: u64) -> Option<&Grant> {
        self.pending
            .iter()
            .chain(&self.queue)
            .map(|(g, _)| g)
            .find(|g| g.peer == peer)
    }

    pub(super) fn changed(&mut self) {
        self.revision += 1;
        self.visible.clear();
        self.allow_from = None;
    }

    /// Allow takes a click once the prompt, on screen since `now`, was there for a while.
    pub(super) fn arm(&mut self, now: MonoTime) {
        self.allow_from = Some(deadline(now, ALLOW_GUARD));
    }

    pub(super) fn armed(&self, now: MonoTime) -> bool {
        self.allow_from.is_some_and(|at| now >= at)
    }

    /// The time left of the prompt and of each grant, by the grant's number.
    pub(super) fn left(&self, now: MonoTime) -> BTreeMap<u64, Remaining> {
        let prompt = (self.pending.iter())
            .map(|(grant, until)| (grant.id, Remaining::new(now, *until, REQUEST_TTL)));
        (self.active.iter())
            .map(|(&id, lease)| (id, Remaining::new(now, lease.expires, LEASE_TTL)))
            .chain(prompt)
            .collect()
    }

    fn touch(&mut self, peer: u64) {
        if let Some(peer) = self.peers.get_mut(&peer) {
            peer.revision += 1;
        }
    }

    /// Tells the connection of `grant`, a request or grant that ended.
    fn ended(&mut self, grant: &Grant, ending: Ending) {
        self.touch(grant.peer);
        if let Some(peer) = self.peers.get_mut(&grant.peer) {
            if peer.ended.len() == MAX_ENDED {
                peer.ended.pop_front();
            }
            peer.ended.push_back((grant.id, ending));
        }
    }

    /// The request shown, or the grant not yet active, uses the user's seat instead of the
    /// separate one it was asked for with. Its time goes on.
    pub(super) fn fall_back(&mut self, id: u64) {
        let pending = self.pending.iter_mut().map(|(grant, _)| grant);
        let active = self.active.values_mut().map(|lease| &mut lease.grant);
        let Some(grant) = pending.chain(active).find(|g| g.id == id) else {
            return;
        };
        let peer = grant.peer;
        let pid = self.peers.get(&peer).map_or(0, |p| p.pid);
        grant.set_access(Access::Input(SeatMode::Existing), pid);
        grant.fallback = true;
        self.touch(peer);
        self.changed();
    }

    pub(super) fn request(
        &mut self,
        peer: u64,
        scope: Scope,
        access: Access,
        now: MonoTime,
    ) -> Result<Grant, &'static str> {
        let &Peer { pid, v2, .. } = self.peers.get(&peer).ok_or("unknown peer")?;
        if self.quiet_until.is_some_and(|until| now < until) || self.requested(peer).is_some() {
            return Err("busy");
        }
        // A client can queue commands before consent. Keep the epoch unpredictable
        // until the new panel has been presented and exact in JSON numbers.
        let mut bytes = [0; 8];
        if rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty())
            != Ok(bytes.len())
        {
            return Err("cannot create grant");
        }
        let mut grant = Grant {
            id: self.next_grant + 1,
            peer,
            label: String::new(),
            scope,
            access,
            fallback: false,
            epoch: u64::from_ne_bytes(bytes) >> 11,
            sole: !v2,
        };
        grant.set_access(access, pid);
        let mut own = 0;
        let mut all = 0;
        for lease in self
            .active
            .values()
            .filter(|l| !l.grant.ended_by(grant.bid()))
        {
            all += 1;
            own +=
                usize::from(lease.grant.peer == peer && lease.grant.access.kind() == access.kind());
        }
        // Every request may be approved, so each already holds a place.
        let requests = self.pending.iter().chain(&self.queue).map(|(g, _)| g);
        all += requests.filter(|g| !g.ended_by(grant.bid())).count();
        if own >= MAX_PER_ACCESS || all >= MAX_ACTIVE {
            return Err("grant limit");
        }
        self.next_grant = grant.id;
        self.queue
            .push_back((grant.clone(), deadline(now, QUEUE_TTL)));
        self.touch(peer);
        self.promote(now);
        Ok(grant)
    }

    /// Show the next request once nothing else waits for the user or for a frame.
    fn promote(&mut self, now: MonoTime) {
        if self.pending.is_some()
            || self.quiet_until.is_some_and(|until| now < until)
            || self.active.values().any(|l| l.awaiting.is_some())
        {
            return;
        }
        if let Some((grant, _)) = self.queue.pop_front() {
            self.touch(grant.peer);
            self.pending = Some((grant, deadline(now, REQUEST_TTL)));
            self.notice = None;
            self.changed();
        }
    }

    pub(super) fn approve(&mut self, now: MonoTime) {
        let Some((grant, _)) = self.pending.take() else {
            return;
        };
        let ended: Vec<u64> = self
            .active
            .iter()
            .filter_map(|(&id, l)| l.grant.ended_by(grant.bid()).then_some(id))
            .collect();
        for id in ended {
            self.retire(id, Ending::Replaced);
        }
        self.touch(grant.peer);
        self.active.insert(
            grant.id,
            Lease {
                grant,
                expires: deadline(now, LEASE_TTL),
                awaiting: Some(deadline(now, SHOW_TTL)),
                seat_until: deadline(now, SEAT_WAIT),
            },
        );
        self.changed();
    }

    pub(super) fn refuse(&mut self, now: MonoTime) {
        self.quiet_until = Some(deadline(now, REFUSAL_PAUSE));
        self.drop_pending(Ending::Denied);
    }

    fn drop_pending(&mut self, ending: Ending) {
        if let Some((grant, _)) = self.pending.take() {
            self.ended(&grant, ending);
            self.changed();
        }
    }

    fn retire(&mut self, id: u64, ending: Ending) -> Option<Grant> {
        let grant = self.active.remove(&id)?.grant;
        self.ended(&grant, ending);
        self.retired.push(grant.clone());
        Some(grant)
    }

    /// End one grant, or every grant and request.
    pub(super) fn take(&mut self, only: Option<u64>, ending: Ending, now: MonoTime) {
        if let Some(id) = only {
            let Some(ended) = self.retire(id, ending) else {
                return;
            };
            // The prompt named the old owner set. Unrelated prompts are only confirmed anew.
            if self
                .pending
                .as_ref()
                .is_some_and(|(next, _)| ended.ended_by(next.bid()))
            {
                self.drop_pending(Ending::PromptOutdated);
            }
        } else {
            for id in self.active.keys().copied().collect::<Vec<_>>() {
                self.retire(id, ending);
            }
            let asked = match ending {
                Ending::TakenBack => Ending::Denied,
                other => other,
            };
            self.drop_requests(asked, |_| true);
        }
        let until = deadline(now, Duration::from_secs(3));
        self.notice = Some((ending.notice().to_owned(), until));
        self.changed();
    }

    /// Drop the requests, shown or queued, that `gone` selects.
    pub(super) fn drop_requests(&mut self, ending: Ending, gone: impl Fn(&Grant) -> bool) {
        if self.pending.as_ref().is_some_and(|(g, _)| gone(g)) {
            self.drop_pending(ending);
        }
        let queue = std::mem::take(&mut self.queue);
        let (ended, kept): (VecDeque<_>, _) = queue.into_iter().partition(|(g, _)| gone(g));
        self.queue = kept;
        for (grant, _) in ended {
            self.ended(&grant, ending);
        }
    }

    /// End a request or grant of `peer`'s own; whether it had one of that number.
    pub(super) fn withdraw(&mut self, peer: u64, id: u64, now: MonoTime) -> bool {
        if self.requested(peer).is_some_and(|g| g.id == id) {
            self.drop_requests(Ending::Returned, |g| g.id == id);
            return true;
        }
        let own = self.active.get(&id).is_some_and(|l| l.grant.peer == peer);
        if own {
            self.take(Some(id), Ending::Returned, now);
        }
        own
    }

    /// End everything `gone` selects, one grant at a time.
    pub(super) fn end_where(
        &mut self,
        ending: Ending,
        now: MonoTime,
        gone: impl Fn(&Grant) -> bool,
    ) {
        let ended: Vec<u64> = self
            .active
            .iter()
            .filter_map(|(&id, l)| gone(&l.grant).then_some(id))
            .collect();
        for id in ended {
            self.take(Some(id), ending, now);
        }
        self.drop_requests(ending, gone);
    }

    pub(super) fn expire(&mut self, now: MonoTime) {
        if self
            .pending
            .as_ref()
            .is_some_and(|(_, until)| now >= *until)
        {
            self.drop_pending(Ending::Unanswered);
        }
        while let Some((grant, _)) = self.queue.pop_front_if(|(_, until)| now >= *until) {
            self.ended(&grant, Ending::Unanswered);
        }
        if self.notice.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.notice = None;
            self.changed();
        }
        let out = |(&id, l): (&u64, &Lease)| (now >= l.expires).then_some(id);
        while let Some(id) = self.active.iter().find_map(out) {
            self.take(Some(id), Ending::Expired, now);
        }
        self.promote(now);
    }

    /// The one grant that was allowed but is not active yet: the next prompt waits for it.
    pub(super) fn awaited(&self) -> Option<&Lease> {
        self.active.values().find(|l| l.awaiting.is_some())
    }

    pub(super) fn activate(&mut self, outputs: impl IntoIterator<Item = OutputId>) {
        let mut outputs = outputs.into_iter().peekable();
        if outputs.peek().is_none() || !outputs.all(|id| self.visible(id)) {
            return;
        }
        let shown = self.active.values_mut().find(|l| l.awaiting.is_some());
        if let Some(lease) = shown {
            lease.awaiting = None;
            let peer = lease.grant.peer;
            self.touch(peer);
        }
    }

    pub(super) fn visible(&self, id: OutputId) -> bool {
        self.visible.contains(&id)
    }

    /// The live screen grants of `peer`.
    pub(super) fn views_of(&self, peer: u64) -> impl Iterator<Item = &Grant> {
        self.active
            .values()
            .filter(move |l| l.awaiting.is_none())
            .map(|l| &l.grant)
            .filter(move |g| g.peer == peer && g.access == Access::Screen)
    }

    /// The live grant of `peer` that `epoch` names, whatever it permits.
    pub(super) fn own(&self, peer: u64, epoch: u64) -> Result<&Grant, &'static str> {
        self.active
            .values()
            .find(|l| l.grant.peer == peer && l.grant.epoch == epoch && l.awaiting.is_none())
            .map(|l| &l.grant)
            .ok_or("inactive grant")
    }

    /// The live grant of `peer` that `epoch` authorizes for `kind`.
    pub(super) fn lease(
        &self,
        peer: u64,
        epoch: u64,
        kind: AccessKind,
    ) -> Result<&Grant, &'static str> {
        let grant = self.own(peer, epoch)?;
        if grant.access.kind() != kind {
            return Err("access not granted");
        }
        Ok(grant)
    }

    #[cfg(test)]
    pub(super) fn authorized(&self, peer: u64, epoch: u64) -> bool {
        self.lease(peer, epoch, AccessKind::Input).is_ok()
    }
}
