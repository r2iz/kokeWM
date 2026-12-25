// SPDX-License-Identifier: GPL-3.0-or-later
//! What clients and animations asked of the outputs since the loop owner last looked:
//! something to draw (since when), frame callbacks to answer, and the outputs whose
//! animations go on.
//!
//! Every applied commit adds to it, including the commits a fence wait applies long after
//! their request was dispatched, so the loop owner takes it after every loop iteration
//! instead of after dispatch. The damage carries the time it was recorded, not the time it
//! was taken: the stats' `t_damage` (m3-plan 3 の 52) does not count the loop owner's work
//! after the dispatch as the client's.
//!
//! A client's commit also records, for the output that paces its surface, when it was
//! applied and the earliest input before it that no commit carried yet: what the output's
//! next frame shows first (the stats' `t_client_commit=` and `t_input=`, m5a-plan T2). That
//! is kept apart from the requests, until the output's next present attempt takes it just
//! before it takes its scene ([`State::take_client_commit`]): a commit applied after the
//! requests were taken (a held one an answer of the frame callbacks let go) and before the
//! scene is in that frame, and so in its line (cp-m5a-4-review G1-4).
//!
//! The damage also names what caused it ([`DamageCause`]), for the outputs' counts of what
//! asked them to draw (`app::frame_counts`, `kokectl debug frames`; judgment-log 146.3).
//!
//! The damage is kept per output (judgment-log 146.5): what asks every output (the cursor,
//! the windows' changes, something drawn that moved, a surface gone, the scanouts' badge,
//! and every commit whose outputs are not known) and what asks some outputs alone (a commit
//! `app::damage_route` routes: of a resting window, of a panel's subsurface or popup, of a
//! lock surface). The clocks' event and VRR's notice are the iteration's, from all of it,
//! a commit asked of no output too ([`RedrawRequests::hand_out`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use koke_time::{Clock, MonoTime};
use koke_timing::ClockEvent;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::State;
use crate::input::OutputId;

/// The redraw requests since the last [`State::take_redraw`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RedrawRequests {
    /// All the damage recorded, wherever it asks: the iteration's damage, which the clocks'
    /// event, VRR's content rate and [`State::redraw_pending`] read; `None` without any.
    all: Option<Damage>,
    /// The damage that asks every output; `None` without one.
    everywhere: Option<Damage>,
    /// The damage asked of some outputs alone.
    routed: BTreeMap<OutputId, Damage>,
    /// The outputs whose frames have frame callbacks to answer (`app::frame_callbacks`;
    /// the fallback timer takes what no output paces itself).
    pub(crate) frame_callbacks: BTreeSet<OutputId>,
    /// A timer, barrier, or change of pacer needs progress independently of a capped scene.
    pub(super) independent_callbacks: BTreeSet<OutputId>,
    /// The outputs whose last frame drew a window in motion: each draws its next frame at
    /// its clock's next chance (ADR-027 decision 7). Not the clients' damage.
    pub(crate) animating: BTreeSet<OutputId>,
}

/// What an output is asked to draw: since when, whether all of it is the pointer's cursor
/// moving alone, and what caused it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Damage {
    /// When a surface first changed or went away; the session's clock (CLOCK_MONOTONIC).
    since: MonoTime,
    /// All of it is the pointer's cursor moving alone (no drag icon with it): an output
    /// that throttles its cursor lets it wait for its content (m5a-plan 3 の 16).
    only_cursor: bool,
    /// What caused it: never empty.
    causes: DamageCauses,
}

/// Where a damage asks for frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// Every output.
    Everywhere,
    /// These outputs alone (none: the damage changes no output's picture).
    Outputs(BTreeSet<OutputId>),
}

/// What the backends hand their outputs in an iteration ([`RedrawRequests::hand_out`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HandOut {
    /// The clocks' event of the iteration: `CursorMoved` if all its damage is the cursor's
    /// alone and the scene does not move, else `Damage`.
    pub(crate) event: ClockEvent,
    /// Whether VRR's content rate and pacing follow on every head: some damage was recorded
    /// (wherever it asks, also nowhere) or the scene moves.
    pub(crate) vrr: bool,
    /// The outputs asked to draw and since when, in the order they were given.
    pub(crate) asked: Vec<(OutputId, MonoTime)>,
}

/// What damaged the outputs: one of the things that ask every output for a frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DamageCause {
    /// A client's commit was applied.
    Commit,
    /// A surface went away.
    Destroyed,
    /// The windows changed without a commit: one moved, went in front or behind, or was
    /// hidden or shown.
    Scene,
    /// Something drawn moved, showed or hid without a commit or a change of the windows.
    Moved,
    /// The pointer's cursor moved.
    Cursor,
    /// What the outputs show on their scanouts alone changed (the capture indicator's badge).
    Scanout,
    /// The backend's device was rebuilt (only a backend adds it, never the state).
    Rebuilt,
    /// The backend's debug scene moves (only a backend adds it, never the state).
    DebugScene,
}

impl DamageCause {
    /// Every cause, in this order.
    pub(crate) const ALL: [Self; 8] = [
        Self::Commit,
        Self::Destroyed,
        Self::Scene,
        Self::Moved,
        Self::Cursor,
        Self::Scanout,
        Self::Rebuilt,
        Self::DebugScene,
    ];

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// A set of [`DamageCause`]s.
#[derive(Copy, Clone, Default, PartialEq, Eq)]
pub(crate) struct DamageCauses(u8);

const _: () = assert!(DamageCause::ALL.len() <= u8::BITS as usize);

impl DamageCauses {
    /// Adds `cause`.
    pub(crate) fn insert(&mut self, cause: DamageCause) {
        self.0 |= cause.bit();
    }

    /// This set, with `cause` added if `present`.
    pub(crate) fn with(mut self, cause: DamageCause, present: bool) -> Self {
        if present {
            self.insert(cause);
        }
        self
    }

    /// The causes of this set and of `other`.
    pub(crate) fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether `cause` is in the set.
    pub(crate) fn contains(self, cause: DamageCause) -> bool {
        self.0 & cause.bit() != 0
    }

    /// Whether the set holds no cause.
    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl<const N: usize> From<[DamageCause; N]> for DamageCauses {
    fn from(causes: [DamageCause; N]) -> Self {
        causes
            .into_iter()
            .fold(Self::default(), |set, cause| set.with(cause, true))
    }
}

impl fmt::Debug for DamageCauses {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(
                DamageCause::ALL
                    .iter()
                    .filter(|&&cause| self.contains(cause)),
            )
            .finish()
    }
}

/// The client commits the outputs' next frames show first (see the module documentation).
#[derive(Clone, Debug, Default)]
pub(crate) struct ShownFirst {
    /// For each output, the earliest client commit applied of a surface it paces since its
    /// last present attempt took its scene.
    by_output: BTreeMap<OutputId, ClientCommit>,
    /// The earliest input since no commit carried one, and when it came (it waits for a
    /// commit).
    input_waiting: Option<MonoTime>,
}

/// A client commit an output's next frame shows first: when it was applied, the earliest
/// input before it that no commit carried yet, and the longest any of the commits it shows
/// first was held for its client's fence (m5b-plan E3; `app::implicit_sync`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClientCommit {
    pub(crate) at: MonoTime,
    pub(crate) input: Option<MonoTime>,
    pub(crate) fence_wait: Option<Duration>,
}

/// An input that no commit followed within this is no client's answer to it: it is
/// forgotten.
const INPUT_ANSWERED_WITHIN: Duration = Duration::from_secs(1);

impl Damage {
    /// `damage` with `cause` added at `at` (its first time stays; it is the cursor's alone
    /// while every cause is), or that alone if there is none.
    fn added(damage: Option<Self>, at: MonoTime, cause: DamageCause) -> Self {
        let cursor = cause == DamageCause::Cursor;
        match damage {
            Some(damage) => Self {
                only_cursor: damage.only_cursor && cursor,
                causes: damage.causes.with(cause, true),
                ..damage
            },
            None => Self {
                since: at,
                only_cursor: cursor,
                causes: DamageCauses::default().with(cause, true),
            },
        }
    }

    /// This damage and `other` as one: the earlier time, the cursor's alone if both are,
    /// the causes of both.
    fn merged(self, other: Self) -> Self {
        Self {
            since: self.since.min(other.since),
            only_cursor: self.only_cursor && other.only_cursor,
            causes: self.causes.union(other.causes),
        }
    }

    /// When the damage first came (the session's clock).
    pub(crate) fn since(&self) -> MonoTime {
        self.since
    }

    /// Whether all of it is the pointer's cursor moving alone.
    pub(crate) fn only_cursor(&self) -> bool {
        self.only_cursor
    }

    /// What caused it.
    pub(crate) fn causes(&self) -> DamageCauses {
        self.causes
    }
}

impl RedrawRequests {
    /// Records damage at `at` caused by `cause`, asked where `route` says; the iteration's
    /// damage takes it wherever it asks (an empty route too).
    pub(super) fn damaged(&mut self, at: MonoTime, cause: DamageCause, route: &Route) {
        self.all = Some(Damage::added(self.all, at, cause));
        match route {
            Route::Everywhere => {
                self.everywhere = Some(Damage::added(self.everywhere, at, cause));
            }
            Route::Outputs(outputs) => {
                for &id in outputs {
                    let routed = Damage::added(self.routed.get(&id).copied(), at, cause);
                    self.routed.insert(id, routed);
                }
            }
        }
    }

    /// What output `id` is asked to draw: the damage asked of it merged with the damage
    /// that asks every output; `None`: nothing.
    pub(crate) fn damage_of(&self, id: OutputId) -> Option<Damage> {
        match (self.everywhere, self.routed.get(&id).copied()) {
            (Some(a), Some(b)) => Some(a.merged(b)),
            (a, b) => a.or(b),
        }
    }

    /// The iteration's damage, wherever it asks (also of no output).
    pub(crate) fn iteration_damage(&self) -> Option<Damage> {
        self.all
    }

    /// Every cause of the iteration's damage.
    #[cfg(test)]
    pub(crate) fn causes(&self) -> DamageCauses {
        self.all.map(|damage| damage.causes).unwrap_or_default()
    }

    /// What the backends hand `outputs` in this iteration, whose scene moves of its own if
    /// `moving_scene` (a rebuilt device, a moving debug scene), at `now`: the clocks' event
    /// and whether VRR follows come from all the iteration's damage, and each output is asked
    /// since its own damage came (since `now` if only the scene moves).
    pub(crate) fn hand_out(
        &self,
        outputs: impl IntoIterator<Item = OutputId>,
        moving_scene: bool,
        now: MonoTime,
    ) -> HandOut {
        let all = self.iteration_damage();
        let event = if all.is_some_and(|d| d.only_cursor()) && !moving_scene {
            ClockEvent::CursorMoved
        } else {
            ClockEvent::Damage
        };
        let vrr = all.is_some() || moving_scene;
        let asked = outputs
            .into_iter()
            .filter_map(|id| {
                let since = self.damage_of(id).map(|d| d.since());
                Some((id, since.or(moving_scene.then_some(now))?))
            })
            .collect();
        HandOut { event, vrr, asked }
    }
}

impl HandOut {
    /// Since when output `id` is asked to draw; `None`: it is not.
    pub(crate) fn since_of(&self, id: OutputId) -> Option<MonoTime> {
        self.asked
            .iter()
            .find_map(|&(asked, since)| (asked == id).then_some(since))
    }
}

impl State {
    /// Takes the redraw requests, once the capture indicator followed the captures
    /// (`app::capture::indicator`): a badge that came or went since the last take asks every
    /// output for a frame in this one, so that the frames the loop owner draws next show it;
    /// so does a subsurface that lost its parent without a commit (`app::damage_route`).
    pub(crate) fn take_redraw(&mut self) -> RedrawRequests {
        self.follow_capture_indicator();
        self.follow_orphaned_subsurfaces();
        std::mem::take(&mut self.redraw)
    }

    /// Takes the client commit that output `id`'s present attempt shows first, if one came
    /// since the output's last attempt took it: the attempt takes it just before it takes its
    /// scene, which shows that commit (and those after it before the scene).
    pub(crate) fn take_client_commit(&mut self, id: OutputId) -> Option<ClientCommit> {
        self.shown_first.by_output.remove(&id)
    }

    /// Output `id` went: no attempt of it will take what it would have shown first, and
    /// what its frames drew is forgotten (`app::drawn_roots`).
    pub(super) fn redraw_output_gone(&mut self, id: OutputId) {
        self.shown_first.by_output.remove(&id);
        self.drawn_roots.gone(id);
    }

    /// Records the applied commit of `surface`, asked of the outputs it can change
    /// (`app::damage_route`): what paces it is asked for what the commit waits for
    /// (`app::frame_callbacks`), and the output that paces it shows it first with the input
    /// before it and the time it waited for its fence. A synchronized subsurface takes its
    /// tree's pacer first: its commit applies with its parent's, before the root's commit gives
    /// the tree its pacer, so a former orphan's would go unseen (W8-R1#8).
    pub(super) fn redraw_committed(&mut self, surface: &WlSurface) {
        self.pace_synchronized_commit(surface);
        let paced = self.paced_output(surface);
        let route = self.commit_route(surface, paced);
        self.damaged(DamageCause::Commit, route);
        let now = self.clock.now();
        let fence_wait = Self::fence_wait_of(surface, now);
        if let Some(output) = paced {
            let input = self
                .shown_first
                .input_waiting
                .take()
                .filter(|&at| now.saturating_duration_since(at) <= INPUT_ANSWERED_WITHIN);
            let commit = self
                .shown_first
                .by_output
                .entry(output)
                .or_insert(ClientCommit {
                    at: now,
                    input,
                    fence_wait: None,
                });
            commit.input = match (commit.input, input) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            commit.fence_wait = commit.fence_wait.max(fence_wait);
        }
        self.pace_commit(surface);
    }

    /// Records that input came now: the next client commit is the answer to it.
    pub(super) fn redraw_input(&mut self) {
        let now = self.clock.now();
        self.shown_first.input_waiting = match self.shown_first.input_waiting {
            Some(at) if now.saturating_duration_since(at) <= INPUT_ANSWERED_WITHIN => Some(at),
            _ => Some(now),
        };
    }

    /// Whether something asked for a redraw since the requests were last taken (input that
    /// waits for a commit is no request, and a client's commit is damage). A frame whose
    /// answers let held commits go after the loop owner took them in an iteration leaves
    /// them for the next one, which it then makes at once.
    pub(crate) fn redraw_pending(&self) -> bool {
        // The damage asked of any output is in `all`.
        let RedrawRequests {
            all,
            everywhere: _,
            routed: _,
            frame_callbacks,
            independent_callbacks: _,
            animating,
        } = &self.redraw;
        all.is_some() || !frame_callbacks.is_empty() || !animating.is_empty()
    }

    /// Asks the clock of output `id` to answer the frame callbacks of the surfaces it paces.
    pub(super) fn redraw_frame_callbacks(&mut self, id: OutputId) {
        self.redraw.frame_callbacks.insert(id);
        self.redraw.independent_callbacks.insert(id);
    }

    /// Asks output `id` for its next frame: its last one drew a window in motion.
    pub(super) fn redraw_animating(&mut self, id: OutputId) {
        self.redraw.animating.insert(id);
    }

    /// Records that a surface went away.
    pub(super) fn redraw_destroyed(&mut self) {
        self.damaged(DamageCause::Destroyed, Route::Everywhere);
    }

    /// Records that the windows changed without a commit: one moved, went in front or
    /// behind, or was hidden or shown. The input method's popups follow their text cursor,
    /// which may have moved with its window (`app::ime::popup`).
    pub(super) fn redraw_scene(&mut self) {
        self.damaged(DamageCause::Scene, Route::Everywhere);
        self.place_input_popups();
    }

    /// Records that something drawn moved, showed or hid without a commit or a change of the
    /// windows: an input method's popup that followed its text cursor.
    pub(super) fn redraw_moved(&mut self) {
        self.damaged(DamageCause::Moved, Route::Everywhere);
    }

    /// Records that the pointer's cursor moved: with nothing else, the damage is the
    /// cursor's alone (a drag's icon moving with it is not).
    pub(super) fn redraw_cursor(&mut self) {
        self.redraw
            .damaged(self.clock.now(), DamageCause::Cursor, &Route::Everywhere);
        self.capture_changed();
    }

    /// Records that what the outputs show on their scanouts alone changed (the capture
    /// indicator's badge, `app::capture`): every output may show something new, and no
    /// capture has anything new to draw.
    pub(super) fn redraw_scanout(&mut self) {
        self.redraw
            .damaged(self.clock.now(), DamageCause::Scanout, &Route::Everywhere);
    }

    /// [`Self::redraw_scanout`] of `outputs` alone: the others' pacing hears of nothing.
    pub(super) fn redraw_scanout_of(&mut self, outputs: BTreeSet<OutputId>) {
        if !outputs.is_empty() {
            self.redraw.damaged(
                self.clock.now(),
                DamageCause::Scanout,
                &Route::Outputs(outputs),
            );
        }
    }

    /// Records damage caused by `cause` now, asked where `route` says: those outputs may
    /// show something new, and so may every capture's offscreen (`app::capture`).
    fn damaged(&mut self, cause: DamageCause, route: Route) {
        self.redraw.damaged(self.clock.now(), cause, &route);
        self.capture_changed();
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use std::collections::BTreeSet;
    use std::os::fd::OwnedFd;
    use std::time::Duration;

    use koke_time::Clock;

    use koke_time::MonoTime;
    use koke_timing::ClockEvent;

    use super::DamageCause::{Commit, Cursor, Destroyed, Moved, Scanout, Scene};
    use super::{DamageCauses, HandOut, RedrawRequests, Route};
    use crate::app::clock::MonotonicClock;
    use crate::input::OutputId;
    use crate::testkit::client::DmabufCreate;
    use crate::testkit::fixture::Fixture;

    /// Whether all the iteration's damage is the cursor's alone.
    fn only_cursor(requests: &RedrawRequests) -> bool {
        requests
            .iteration_damage()
            .is_some_and(|damage| damage.only_cursor())
    }

    /// Damage and no frame callbacks.
    fn only_damage(requests: &RedrawRequests) -> bool {
        requests.iteration_damage().is_some() && requests.frame_callbacks.is_empty()
    }

    fn nothing_left(fixture: &mut Fixture) {
        assert_eq!(
            fixture.state_mut().take_redraw(),
            RedrawRequests::default(),
            "taking empties the requests"
        );
    }

    #[test]
    fn a_commit_asks_for_a_redraw_and_a_frame_request_for_callbacks() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        assert!(only_damage(&fixture.state_mut().take_redraw()));
        nothing_left(&mut fixture);

        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let requests = fixture.state_mut().take_redraw();
        assert!(requests.iteration_damage().is_some());
        assert_eq!(
            requests.frame_callbacks,
            BTreeSet::from([fixture.output_id()]),
            "the window's output paces it"
        );
        nothing_left(&mut fixture);

        client.destroy_toplevel(toplevel).expect("destroyed");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            fixture
                .state_mut()
                .take_redraw()
                .iteration_damage()
                .is_some()
        );
    }

    /// C11: a commit held by a fence wait asks for its redraw when the wait applies it.
    #[test]
    fn a_commit_applied_after_its_fence_asks_for_a_redraw() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let (read, write): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");
        let buffer = client
            .create_dmabuf(read, DmabufCreate::Immediate)
            .expect("a dmabuf");
        client
            .ack_configure_and_attach_buffer(toplevel, buffer)
            .expect("the buffer commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.settle(&mut [&mut client]).expect("settled");
        // The initial commit (without a buffer) was applied; the buffer commit waits.
        fixture.state_mut().take_redraw();
        fixture.settle(&mut [&mut client]).expect("settled");
        nothing_left(&mut fixture);

        rustix::io::write(&write, b"x").expect("the fence signals");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert!(only_damage(&fixture.state_mut().take_redraw()));
    }

    /// m5a-plan 3 の 16: a pointer motion alone is the cursor's damage; any other damage
    /// since the requests were taken, before or after it, is not.
    #[test]
    fn a_pointer_motion_alone_is_the_cursors_damage() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        fixture.state_mut().take_redraw();

        fixture.state_mut().cursor_moved();
        fixture.state_mut().cursor_moved();
        let requests = fixture.state_mut().take_redraw();
        assert!(requests.iteration_damage().is_some());
        assert!(only_cursor(&requests), "{requests:?}");
        assert_eq!(requests.causes(), DamageCauses::from([Cursor]));
        nothing_left(&mut fixture);

        fixture.state_mut().cursor_moved();
        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let requests = fixture.state_mut().take_redraw();
        assert!(!only_cursor(&requests), "then a commit");
        assert_eq!(requests.causes(), DamageCauses::from([Cursor, Commit]));

        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.state_mut().cursor_moved();
        assert!(
            !only_cursor(&fixture.state_mut().take_redraw()),
            "a commit first"
        );
    }

    /// Judgment-log 146.3: the damage names its causes, each once however often it came (a
    /// client's commit, a surface that went, the windows' change, something drawn that moved,
    /// the cursor, the scanouts' badge); a frame request's iteration carries its commit's
    /// cause with the frame callbacks; taking the requests empties the causes.
    #[test]
    fn each_damage_names_its_cause() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        assert!(
            fixture.state_mut().take_redraw().causes().contains(Commit),
            "the map's commits"
        );
        nothing_left(&mut fixture);

        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let requests = fixture.state_mut().take_redraw();
        assert_eq!(requests.causes(), DamageCauses::from([Commit]));
        assert_eq!(
            requests.frame_callbacks,
            BTreeSet::from([fixture.output_id()])
        );
        nothing_left(&mut fixture);

        let state = fixture.state_mut();
        state.redraw_destroyed();
        assert_eq!(
            state.take_redraw().causes(),
            DamageCauses::from([Destroyed])
        );
        state.redraw_scene();
        state.redraw_scene();
        assert_eq!(state.take_redraw().causes(), DamageCauses::from([Scene]));
        state.redraw_moved();
        assert_eq!(state.take_redraw().causes(), DamageCauses::from([Moved]));
        state.redraw_cursor();
        let requests = state.take_redraw();
        assert_eq!(requests.causes(), DamageCauses::from([Cursor]));
        assert!(only_cursor(&requests));
        state.redraw_scanout();
        let requests = state.take_redraw();
        assert_eq!(requests.causes(), DamageCauses::from([Scanout]));
        assert!(!only_cursor(&requests));
        state.redraw_scanout();
        state.redraw_moved();
        state.redraw_cursor();
        let requests = state.take_redraw();
        assert_eq!(
            requests.causes(),
            DamageCauses::from([Moved, Cursor, Scanout])
        );
        assert!(!only_cursor(&requests));
        nothing_left(&mut fixture);

        client.destroy_toplevel(toplevel).expect("destroyed");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let requests = fixture.state_mut().take_redraw();
        assert!(requests.causes().contains(Destroyed), "{requests:?}");
        assert!(!requests.causes().contains(Cursor), "{requests:?}");
        nothing_left(&mut fixture);
    }

    /// T2 (ADR-006's M5a addendum S2, 1): a commit of a surface an output paces records when
    /// it was applied, for that output: the earliest since the requests were taken, with the
    /// earliest input before it that no commit carried yet (an input carried once). Input
    /// alone asks for no redraw.
    #[test]
    fn a_commit_records_its_time_and_the_input_before_it_for_its_output() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        fixture.state_mut().take_redraw();
        let output = fixture.output_id();
        // The map's commits, which a frame of the output would have taken.
        fixture.state_mut().take_client_commit(output);

        let before = MonotonicClock.now();
        fixture.key(30, true);
        fixture.key(30, false);
        assert!(
            !fixture.state_mut().redraw_pending(),
            "input alone asks for nothing"
        );
        let typed = MonotonicClock.now();
        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let committed = MonotonicClock.now();
        std::thread::sleep(Duration::from_millis(2));
        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert!(
            fixture
                .state_mut()
                .take_redraw()
                .iteration_damage()
                .is_some(),
            "a commit is damage"
        );
        let commit = fixture
            .state_mut()
            .take_client_commit(output)
            .expect("the window's output");
        assert!(typed <= commit.at && commit.at <= committed, "{commit:?}");
        let input = commit.input.expect("the key before it");
        assert!(before <= input && input <= typed, "{commit:?}");
        assert_eq!(
            fixture.state_mut().take_client_commit(output),
            None,
            "taken once"
        );

        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.state_mut().take_redraw();
        let commit = fixture.state_mut().take_client_commit(output).expect("one");
        assert_eq!(commit.input, None, "the input was carried once");
    }

    /// cp-m5a-4-review G1-4: the commit an output's next frame shows first is kept until
    /// that frame takes it, not with the redraw requests: one applied before the requests
    /// were taken is still the next frame's after.
    #[test]
    fn the_commit_shown_first_waits_for_its_outputs_frame_not_the_requests() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        fixture.state_mut().take_redraw();
        let output = fixture.output_id();
        // The map's commits, which a frame of the output would have taken.
        fixture.state_mut().take_client_commit(output);

        let before = MonotonicClock.now();
        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.state_mut().take_redraw();
        assert!(!fixture.state_mut().redraw_pending());
        let commit = fixture
            .state_mut()
            .take_client_commit(output)
            .expect("still there after the requests were taken");
        assert!(before <= commit.at, "{commit:?}");
    }

    /// C2-02 (m3-plan 3 の 52): the damage carries the time its first commit was applied, not
    /// the time the loop owner takes it after the iteration's other work; a later commit
    /// keeps that time.
    #[test]
    fn the_damage_carries_the_time_of_its_first_commit() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        fixture.state_mut().take_redraw();

        let before = MonotonicClock.now();
        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let after = MonotonicClock.now();
        std::thread::sleep(Duration::from_millis(5));
        client.request_frame(toplevel).expect("a frame request");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let output = fixture.output_id();
        let since = fixture
            .state_mut()
            .take_redraw()
            .damage_of(output)
            .expect("damage")
            .since();
        assert!(
            before <= since && since <= after,
            "{since:?} not in [{before:?}, {after:?}]"
        );
    }

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    /// P4 (judgment-log 146.5): what an output is asked is the damage that asks every output
    /// merged with the damage asked of it alone; the iteration's damage is all of it. Taking
    /// the requests empties the three.
    #[test]
    fn damage_of_merges_what_asks_every_output_with_what_was_asked_of_it() {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let [a, b] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        fixture.state_mut().take_redraw();
        let committed = MonotonicClock.now();
        let state = fixture.state_mut();
        state
            .redraw
            .damaged(committed, Commit, &Route::Outputs(BTreeSet::from([a])));
        state.redraw_cursor();
        let requests = state.take_redraw();

        let of_a = requests.damage_of(a).expect("asked of A");
        assert_eq!(of_a.causes(), DamageCauses::from([Commit, Cursor]));
        assert_eq!(of_a.since(), committed, "since the commit");
        assert!(!of_a.only_cursor(), "not the cursor's alone");
        let of_b = requests.damage_of(b).expect("asked of B");
        assert_eq!(of_b.causes(), DamageCauses::from([Cursor]));
        assert!(of_b.only_cursor(), "the cursor's alone");
        assert!(committed <= of_b.since(), "since the motion");
        let all = requests.iteration_damage().expect("the iteration's");
        assert_eq!(all.causes(), DamageCauses::from([Commit, Cursor]));
        assert!(!all.only_cursor());
        assert_eq!(all.since(), committed);
        nothing_left(&mut fixture);
        let requests = fixture.state_mut().take_redraw();
        assert_eq!(
            (
                requests.damage_of(a),
                requests.damage_of(b),
                requests.iteration_damage()
            ),
            (None, None, None),
            "taken"
        );
    }

    /// P4 (CL-05, P4-06): the hand-out of an iteration, over three outputs: the event and
    /// VRR from all its damage (wherever it asks), each output asked since its own damage
    /// (since now while only the scene moves).
    #[test]
    fn the_hand_out_is_the_iterations() {
        let (a, b, c) = (OutputId(1), OutputId(2), OutputId(3));
        let outputs = [a, b, c];
        let now = at(100);
        let hand_out =
            |requests: &RedrawRequests, moving: bool| requests.hand_out(outputs, moving, now);

        let nothing = RedrawRequests::default();
        assert_eq!(
            hand_out(&nothing, false),
            HandOut {
                event: ClockEvent::Damage,
                vrr: false,
                asked: Vec::new(),
            },
            "nothing"
        );

        let mut cursor = RedrawRequests::default();
        cursor.damaged(at(10), Cursor, &Route::Everywhere);
        assert_eq!(
            hand_out(&cursor, false),
            HandOut {
                event: ClockEvent::CursorMoved,
                vrr: true,
                asked: vec![(a, at(10)), (b, at(10)), (c, at(10))],
            },
            "the cursor alone"
        );

        let mut commit = cursor.clone();
        commit.damaged(at(20), Commit, &Route::Everywhere);
        assert_eq!(
            hand_out(&commit, false).event,
            ClockEvent::Damage,
            "a commit and the cursor"
        );
        assert_eq!(
            hand_out(&cursor, true),
            HandOut {
                event: ClockEvent::Damage,
                vrr: true,
                asked: vec![(a, at(10)), (b, at(10)), (c, at(10))],
            },
            "the cursor with a moving scene"
        );

        assert_eq!(
            hand_out(&nothing, true),
            HandOut {
                event: ClockEvent::Damage,
                vrr: true,
                asked: vec![(a, now), (b, now), (c, now)],
            },
            "a moving scene alone"
        );

        let mut routed = RedrawRequests::default();
        routed.damaged(at(5), Scene, &Route::Outputs(BTreeSet::from([a])));
        routed.damaged(at(10), Cursor, &Route::Everywhere);
        let given = hand_out(&routed, false);
        assert_eq!(
            given,
            HandOut {
                event: ClockEvent::Damage,
                vrr: true,
                asked: vec![(a, at(5)), (b, at(10)), (c, at(10))],
            },
            "a scene asked of A with the cursor everywhere"
        );
        assert_eq!(
            (given.since_of(a), given.since_of(OutputId(4))),
            (Some(at(5)), None)
        );

        let mut alone = RedrawRequests::default();
        alone.damaged(at(7), Commit, &Route::Outputs(BTreeSet::from([b])));
        assert_eq!(
            hand_out(&alone, false),
            HandOut {
                event: ClockEvent::Damage,
                vrr: true,
                asked: vec![(b, at(7))],
            },
            "a commit asked of B alone"
        );
    }
}
