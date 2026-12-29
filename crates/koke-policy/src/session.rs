// SPDX-License-Identifier: GPL-3.0-or-later
//! The session with a policy in another process (m2-plan 3.11, 4.3, W1): which connection
//! holds it, the handshake, and the sequence numbers and deadlines of requests.
//!
//! The handshake chooses a version of the contract (ADR-022 decisions 3, 4): each side
//! speaks a range of [`Versions`], the host says its range in `Hello`, and kokeWM welcomes
//! it with the highest version both speak, or refuses it when there is none.

use std::fmt;
use std::time::Duration;

use koke_time::MonoTime;

use crate::contract::{Answer, Hello, Request, RequestKind, ToPolicy, World};

/// The versions of the contract this kokeWM speaks (ADR-022 decision 4's table: stage 8 adds
/// the user's messages and the overlays and retains versions 2 to 7, k = 2: a host of the
/// first stage alone is refused, J-273; m8-stage5-freeze 2). A session of version 5 has its parts (text shadows, live cursors, the
/// overview's sends) checked here; the app draws the text shadows, plays and draws the live
/// cursors and applies the sends (m8-plan 3).
pub const PROTOCOL_VERSIONS: Versions = Versions {
    lowest: 2,
    highest: 8,
};

/// The highest version of the contract this kokeWM speaks.
pub const PROTOCOL_VERSION: u32 = PROTOCOL_VERSIONS.highest();

/// A range of versions of the contract, both ends included: never empty, and never below
/// version 1.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Versions {
    lowest: u32,
    highest: u32,
}

impl Versions {
    /// The versions from `lowest` to `highest`; `None` when that names none (`lowest` 0,
    /// or above `highest`).
    pub const fn new(lowest: u32, highest: u32) -> Option<Self> {
        if lowest == 0 || lowest > highest {
            return None;
        }
        Some(Self { lowest, highest })
    }

    /// The versions a host's `hello` says it speaks: from its `min_version` (from its
    /// `protocol_version` when that is 0) to its `protocol_version`.
    pub fn of_hello(hello: &Hello) -> Option<Self> {
        let lowest = match hello.min_version {
            0 => hello.protocol_version,
            lowest => lowest,
        };
        Self::new(lowest, hello.protocol_version)
    }

    /// The lowest version.
    pub const fn lowest(self) -> u32 {
        self.lowest
    }

    /// The highest version.
    pub const fn highest(self) -> u32 {
        self.highest
    }

    /// The highest version in both `self` and `other`, if they meet.
    pub fn highest_shared(self, other: Self) -> Option<u32> {
        let highest = self.highest.min(other.highest);
        (highest >= self.lowest.max(other.lowest)).then_some(highest)
    }
}

impl fmt::Display for Versions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.lowest == self.highest {
            write!(f, "{}", self.lowest)
        } else {
            write!(f, "{} to {}", self.lowest, self.highest)
        }
    }
}

/// The `Welcome` of a session of `protocol_version`: from version 3, with the caps of the UI
/// this kokeWM takes ([`crate::ui::limits::announced`]); from version 4, with the caps of
/// version 4's declarations ([`crate::limits::announced`]; version 5 announces no more: its
/// caps are the contract's fixed ones, m8-stage5-freeze 0).
pub fn welcome(protocol_version: u32) -> ToPolicy {
    ToPolicy::Welcome {
        protocol_version,
        ui_limits: (protocol_version >= 3).then(crate::ui::limits::announced),
        declaration_limits: (protocol_version >= 4).then(crate::limits::announced),
    }
}

/// How many deadlines in a row a policy misses before it is [`Link::Unresponsive`].
pub const UNRESPONSIVE_AFTER: u32 = 3;

/// Where the session is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// No policy is connected.
    Disconnected,
    /// A policy connected and has not said `Hello` yet.
    Handshaking,
    /// The policy answers requests.
    Ready,
    /// The policy missed [`UNRESPONSIVE_AFTER`] deadlines in a row: it is asked nothing
    /// until it reconnects.
    Unresponsive,
}

/// A request the [`Arbiter`] numbered.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "one at a time, sent as it is made"
)]
pub enum Issued {
    /// Send it: its answer is awaited until its deadline.
    Send(Request),
    /// No policy that answers is connected: nothing is sent and no answer is awaited.
    Unanswered {
        /// The request's sequence number, which no other request has.
        seq: u64,
    },
}

impl Issued {
    /// The request's sequence number.
    pub fn seq(&self) -> u64 {
        match self {
            Self::Send(request) => request.seq,
            Self::Unanswered { seq } => *seq,
        }
    }
}

/// Why a connection is refused or ended. After any of them, close the connection.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    /// Another connection holds the session.
    #[error("a policy is connected already")]
    Busy,
    /// The policy sent a message that its place in the session does not allow.
    #[error("a policy sent {0} out of order")]
    OutOfOrder(&'static str),
    /// The policy speaks no version of the contract kokeWM speaks.
    #[error("a policy speaks protocol versions {theirs}, kokeWM {ours}")]
    Version {
        /// What the policy speaks.
        theirs: Versions,
        /// What kokeWM speaks.
        ours: Versions,
    },
    /// The policy's `Hello` names no versions: its `protocol_version` is 0, or its
    /// `min_version` is above it.
    #[error(
        "a policy's hello names no protocol versions (highest {protocol_version}, \
         lowest {min_version})"
    )]
    NoVersions {
        /// The `Hello`'s highest version.
        protocol_version: u32,
        /// The `Hello`'s lowest version.
        min_version: u32,
    },
}

/// The sequence numbers and deadlines of the requests to a policy in another process, and
/// which connection holds the session; it carries no messages and keeps no world.
///
/// Times passed to it never go back. An answer counts if it came by its request's deadline
/// (at the deadline is in time); a later one, a second one and one to no request are
/// dropped and counted.
#[derive(Debug)]
pub struct Arbiter {
    link: Link,
    /// The versions of the contract kokeWM speaks.
    versions: Versions,
    /// The version the handshake chose, while a policy holds the session after it.
    version: Option<u32>,
    /// The next request's sequence number.
    next_seq: u64,
    /// The requests that await their answer, by deadline.
    pending: Vec<Pending>,
    /// Deadlines missed since the policy (re)connected or last answered in time.
    misses: u32,
    dropped: u64,
}

/// A request that awaits its answer.
#[derive(Debug)]
struct Pending {
    seq: u64,
    deadline: MonoTime,
}

impl Default for Arbiter {
    fn default() -> Self {
        Self::new()
    }
}

impl Arbiter {
    /// No policy connected yet; kokeWM speaks [`PROTOCOL_VERSIONS`].
    pub fn new() -> Self {
        Self::speaking(PROTOCOL_VERSIONS)
    }

    /// No policy connected yet; kokeWM speaks `versions`.
    pub fn speaking(versions: Versions) -> Self {
        Self {
            link: Link::Disconnected,
            versions,
            version: None,
            next_seq: 1,
            pending: Vec::new(),
            misses: 0,
            dropped: 0,
        }
    }

    /// Where the session is.
    pub fn link(&self) -> Link {
        self.link
    }

    /// The version of the contract the handshake chose, from the policy's `Hello` until it
    /// disconnects.
    pub fn version(&self) -> Option<u32> {
        self.version
    }

    /// A policy connected: it holds the session unless another connection does.
    pub fn connect(&mut self) -> Result<(), SessionError> {
        if self.link != Link::Disconnected {
            return Err(SessionError::Busy);
        }
        self.link = Link::Handshaking;
        Ok(())
    }

    /// The connection that holds the session closed: the requests waiting will not be
    /// answered.
    pub fn disconnect(&mut self) {
        self.link = Link::Disconnected;
        self.version = None;
        self.pending.clear();
        self.misses = 0;
    }

    /// The policy said `hello`: what to send it first (`Welcome` with the highest version
    /// both speak, then the whole `world`).
    pub fn hello(&mut self, hello: &Hello, world: World) -> Result<[ToPolicy; 2], SessionError> {
        match self.link {
            Link::Handshaking => {}
            Link::Disconnected => return Err(SessionError::OutOfOrder("a hello")),
            Link::Ready | Link::Unresponsive => {
                self.disconnect();
                return Err(SessionError::OutOfOrder("a second hello"));
            }
        }
        let chosen = Versions::of_hello(hello)
            .ok_or(SessionError::NoVersions {
                protocol_version: hello.protocol_version,
                min_version: hello.min_version,
            })
            .and_then(|theirs| {
                self.versions
                    .highest_shared(theirs)
                    .ok_or(SessionError::Version {
                        theirs,
                        ours: self.versions,
                    })
            });
        let protocol_version = match chosen {
            Ok(version) => version,
            Err(e) => {
                self.disconnect();
                return Err(e);
            }
        };
        self.link = Link::Ready;
        self.version = Some(protocol_version);
        Ok([welcome(protocol_version), ToPolicy::FullState(world)])
    }

    /// Numbers a request of `kind` made at `now` that the policy has `budget` to answer
    /// (sent as whole milliseconds, rounded down).
    pub fn request(&mut self, kind: RequestKind, budget: Duration, now: MonoTime) -> Issued {
        let seq = self.next_seq;
        self.next_seq += 1;
        if self.link != Link::Ready {
            return Issued::Unanswered { seq };
        }
        let deadline = now
            .checked_add(budget)
            .expect("a deadline within the monotonic clock's range");
        let at = self.pending.partition_point(|p| p.deadline <= deadline);
        self.pending.insert(at, Pending { seq, deadline });
        Issued::Send(Request {
            seq,
            budget_ms: u32::try_from(budget.as_millis()).unwrap_or(u32::MAX),
            kind,
        })
    }

    /// The policy's `answer`, received at `at`: `Some` if its request awaits it (the
    /// misses in a row start over), `None` if it is dropped. The deadlines that passed
    /// before `at` are missed first.
    pub fn answer(&mut self, answer: Answer, at: MonoTime) -> Result<Option<Answer>, SessionError> {
        match self.link {
            Link::Ready | Link::Unresponsive => {}
            Link::Disconnected | Link::Handshaking => {
                self.disconnect();
                return Err(SessionError::OutOfOrder("an answer"));
            }
        }
        self.miss(|deadline| deadline < at);
        let Some(index) = self.pending.iter().position(|p| p.seq == answer.seq) else {
            self.dropped += 1;
            return Ok(None);
        };
        self.pending.remove(index);
        self.misses = 0;
        Ok(Some(answer))
    }

    /// Ends the requests whose deadline passed by `now`: their sequence numbers, oldest
    /// deadline first.
    pub fn expire(&mut self, now: MonoTime) -> Vec<u64> {
        self.miss(|deadline| deadline <= now)
    }

    /// The earliest deadline of a request that awaits its answer.
    pub fn next_deadline(&self) -> Option<MonoTime> {
        self.pending.first().map(|p| p.deadline)
    }

    /// How many answers were dropped: late, a second time, or to no request.
    pub fn dropped_answers(&self) -> u64 {
        self.dropped
    }

    /// Ends the requests whose deadline `passed` as missed, and gives up on a policy that
    /// missed [`UNRESPONSIVE_AFTER`] in a row (with every request that awaits it).
    fn miss(&mut self, passed: impl Fn(MonoTime) -> bool) -> Vec<u64> {
        let count = self.pending.partition_point(|p| passed(p.deadline));
        let missed: Vec<u64> = self.pending.drain(..count).map(|p| p.seq).collect();
        let count = u32::try_from(missed.len()).unwrap_or(u32::MAX);
        self.misses = self.misses.saturating_add(count);
        if self.link == Link::Ready && self.misses >= UNRESPONSIVE_AFTER {
            self.link = Link::Unresponsive;
            self.pending.clear();
        }
        missed
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::{Clock, ManualClock, MonoTime};

    use proptest::prelude::*;

    use super::{
        Arbiter, Issued, Link, PROTOCOL_VERSION, PROTOCOL_VERSIONS, SessionError,
        UNRESPONSIVE_AFTER, Versions, welcome,
    };
    use crate::contract::{
        Answer, CallbackId, Hello, OwnerKind, Point, Reply, Request, RequestKind, ToPolicy,
        UiLimits, World,
    };

    const BUDGET: Duration = Duration::from_millis(100);

    fn clock() -> ManualClock {
        ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(1)))
    }

    fn world(serial: u64) -> World {
        World {
            serial,
            outputs: Vec::new(),
            windows: Vec::new(),
            stack: Vec::new(),
            window_focus: None,
            keyboard_owner_kind: OwnerKind::None,
            pointer: Some(Point { x: 0.0, y: 0.0 }),
            groups: Vec::new(),
        }
    }

    fn hello() -> Hello {
        Hello {
            protocol_version: PROTOCOL_VERSION,
            host_name: "test".into(),
            min_version: 0,
        }
    }

    fn binding() -> RequestKind {
        RequestKind::Binding {
            callback: CallbackId(7),
            pointer: None,
        }
    }

    fn answer(seq: u64) -> Answer {
        Answer {
            seq,
            reply: Reply::Commands(Vec::new()),
            along: Vec::new(),
        }
    }

    fn ready() -> Arbiter {
        let mut arbiter = Arbiter::new();
        arbiter.connect().unwrap();
        arbiter.hello(&hello(), world(1)).unwrap();
        arbiter
    }

    /// Sends a request at the clock's time, which a ready arbiter sends.
    fn send(arbiter: &mut Arbiter, clock: &ManualClock) -> u64 {
        match arbiter.request(binding(), BUDGET, clock.now()) {
            Issued::Send(request) => request.seq,
            Issued::Unanswered { .. } => panic!("a ready policy is sent requests"),
        }
    }

    #[test]
    fn a_policy_gets_the_whole_world_when_it_connects_and_again_when_it_reconnects() {
        let mut arbiter = Arbiter::new();
        assert_eq!(arbiter.link(), Link::Disconnected);
        arbiter.connect().unwrap();
        assert_eq!(arbiter.link(), Link::Handshaking);
        assert_eq!(
            arbiter.hello(&hello(), world(1)),
            Ok([welcome(PROTOCOL_VERSION), ToPolicy::FullState(world(1))])
        );
        assert_eq!(arbiter.link(), Link::Ready);

        arbiter.disconnect();
        assert_eq!(arbiter.link(), Link::Disconnected);
        arbiter.connect().unwrap();
        let [_, full] = arbiter.hello(&hello(), world(9)).unwrap();
        assert_eq!(full, ToPolicy::FullState(world(9)));
        assert_eq!(arbiter.link(), Link::Ready);
    }

    #[test]
    fn a_second_connection_is_refused_while_one_holds_the_session() {
        let mut arbiter = Arbiter::new();
        arbiter.connect().unwrap();
        assert_eq!(arbiter.connect(), Err(SessionError::Busy));
        arbiter.hello(&hello(), world(1)).unwrap();
        assert_eq!(arbiter.connect(), Err(SessionError::Busy));
        assert_eq!(arbiter.link(), Link::Ready, "the first connection keeps it");
        arbiter.disconnect();
        assert_eq!(arbiter.connect(), Ok(()));
    }

    #[test]
    fn a_policy_of_another_protocol_version_is_refused() {
        let mut arbiter = Arbiter::new();
        arbiter.connect().unwrap();
        let other = Hello {
            protocol_version: PROTOCOL_VERSION + 1,
            host_name: "future".into(),
            min_version: 0,
        };
        assert_eq!(
            arbiter.hello(&other, world(1)),
            Err(SessionError::Version {
                theirs: Versions::new(PROTOCOL_VERSION + 1, PROTOCOL_VERSION + 1).unwrap(),
                ours: PROTOCOL_VERSIONS,
            })
        );
        assert_eq!(arbiter.link(), Link::Disconnected);
        assert_eq!(arbiter.version(), None);
    }

    /// A hello that names no versions (version 0, or a lowest above the highest) is
    /// refused.
    #[test]
    fn a_hello_that_names_no_versions_is_refused() {
        for (protocol_version, min_version) in [(0, 0), (1, 2), (0, 1)] {
            let mut arbiter = Arbiter::new();
            arbiter.connect().unwrap();
            let hello = Hello {
                protocol_version,
                host_name: "odd".into(),
                min_version,
            };
            assert_eq!(
                arbiter.hello(&hello, world(1)),
                Err(SessionError::NoVersions {
                    protocol_version,
                    min_version
                })
            );
            assert_eq!(arbiter.link(), Link::Disconnected);
        }
    }

    /// Stage 8 still accepts the second stage (k = 2).
    #[test]
    fn this_kokewm_speaks_versions_2_to_8() {
        assert_eq!(PROTOCOL_VERSIONS, Versions::new(2, 8).unwrap());
        assert_eq!(PROTOCOL_VERSION, PROTOCOL_VERSIONS.highest());
        assert_eq!(Versions::new(0, 1), None);
        assert_eq!(Versions::new(2, 1), None);
    }

    /// A host's hello, as numbers that may name no versions.
    fn any_hello() -> impl Strategy<Value = Hello> {
        (0..10_u32, 0..10_u32).prop_map(|(protocol_version, min_version)| Hello {
            protocol_version,
            host_name: "any".into(),
            min_version,
        })
    }

    fn any_versions() -> impl Strategy<Value = Versions> {
        (1..9_u32, 0..4_u32)
            .prop_map(|(lowest, more)| Versions::new(lowest, lowest + more).unwrap())
    }

    proptest! {
        /// The version a kokeWM of any range chooses for any hello (ADR-022 decision 4): the
        /// highest that both ranges hold, or none (and the connection is refused) when the
        /// hello names no versions or the ranges do not meet.
        #[test]
        fn the_chosen_version_is_the_highest_both_speak(ours in any_versions(), hello in any_hello()) {
            let lowest = if hello.min_version == 0 { hello.protocol_version } else { hello.min_version };
            let named = hello.protocol_version > 0 && lowest <= hello.protocol_version;
            let both = (lowest.max(ours.lowest())..=hello.protocol_version.min(ours.highest())).last();
            let mut arbiter = Arbiter::speaking(ours);
            arbiter.connect().unwrap();
            match arbiter.hello(&hello, world(1)) {
                Ok([welcome, full]) => {
                    let chosen = both.filter(|_| named).expect("a welcome only with a version both speak");
                    prop_assert_eq!(welcome, super::welcome(chosen));
                    prop_assert_eq!(full, ToPolicy::FullState(world(1)));
                    prop_assert!((ours.lowest()..=ours.highest()).contains(&chosen));
                    prop_assert!((lowest..=hello.protocol_version).contains(&chosen));
                    prop_assert_eq!(arbiter.version(), Some(chosen));
                    prop_assert_eq!(arbiter.link(), Link::Ready);
                }
                Err(SessionError::NoVersions { .. }) => {
                    prop_assert!(!named);
                    prop_assert_eq!(arbiter.link(), Link::Disconnected);
                }
                Err(SessionError::Version { theirs, ours: refused_by }) => {
                    prop_assert!(named);
                    prop_assert_eq!(both, None);
                    prop_assert_eq!(theirs, Versions::new(lowest, hello.protocol_version).unwrap());
                    prop_assert_eq!(refused_by, ours);
                    prop_assert_eq!(arbiter.link(), Link::Disconnected);
                    prop_assert_eq!(arbiter.version(), None);
                }
                Err(other) => prop_assert!(false, "unexpected {other:?}"),
            }
        }
    }

    /// A host that speaks this kokeWM's version and newer ones (ADR-022 decision 4: a host
    /// started again after a package update, under the kokeWM that still runs) is welcomed
    /// with the highest version both speak.
    #[test]
    fn a_host_that_also_speaks_newer_versions_is_welcomed_with_ours() {
        let mut arbiter = Arbiter::new();
        arbiter.connect().unwrap();
        let newer = Hello {
            protocol_version: PROTOCOL_VERSION + 2,
            host_name: "newer".into(),
            min_version: PROTOCOL_VERSION,
        };
        let [welcomed, _] = arbiter.hello(&newer, world(1)).unwrap();
        assert_eq!(welcomed, welcome(PROTOCOL_VERSION));
        assert_eq!(arbiter.link(), Link::Ready);
    }

    /// A host of version 1 alone (M2's, which sends no `min_version`, and M3's) is refused
    /// (k = 2): kokeWM speaks [2, 8], and the connection ends as one whose versions do not meet.
    #[test]
    fn a_host_of_version_1_alone_is_refused() {
        for min_version in [0, 1] {
            let mut arbiter = Arbiter::new();
            arbiter.connect().unwrap();
            let v1 = Hello {
                protocol_version: 1,
                host_name: "m2".into(),
                min_version,
            };
            assert_eq!(
                arbiter.hello(&v1, world(1)),
                Err(SessionError::Version {
                    theirs: Versions::new(1, 1).unwrap(),
                    ours: PROTOCOL_VERSIONS,
                })
            );
            assert_eq!(arbiter.link(), Link::Disconnected);
        }
    }

    /// From version 3 the welcome announces the caps of the UI this kokeWM takes (the user's
    /// answer of 2026-10-23: the node cap is told at the handshake, so that a later kokeWM
    /// may raise it); a session of a lower version has no UI and is told none. From version 4
    /// it announces the caps of version 4's declarations too (m7-stage4-freeze 1.7).
    #[test]
    fn a_welcome_of_version_3_announces_the_node_cap_and_of_4_the_declarations_caps() {
        let ui = Some(UiLimits { max_nodes: 4096 });
        for (highest, ui_limits, declaration_limits) in [
            (8, ui, Some(crate::limits::announced())),
            (7, ui, Some(crate::limits::announced())),
            (6, ui, Some(crate::limits::announced())),
            (5, ui, Some(crate::limits::announced())),
            (4, ui, Some(crate::limits::announced())),
            (3, ui, None),
            (2, None, None),
        ] {
            let mut arbiter = Arbiter::new();
            arbiter.connect().unwrap();
            let host = Hello {
                protocol_version: highest,
                host_name: "host".into(),
                min_version: 1,
            };
            let [welcomed, _] = arbiter.hello(&host, world(1)).unwrap();
            assert_eq!(
                welcomed,
                ToPolicy::Welcome {
                    protocol_version: highest,
                    ui_limits,
                    declaration_limits,
                },
                "a host of versions 1 to {highest}"
            );
        }
        assert_eq!(
            crate::ui::limits::announced().max_nodes as usize,
            crate::ui::limits::MAX_NODES,
            "the cap announced is the cap kokeWM checks"
        );
    }

    #[test]
    fn a_message_out_of_the_handshake_order_ends_the_connection() {
        let clock = clock();
        let mut arbiter = Arbiter::new();
        arbiter.connect().unwrap();
        assert_eq!(
            arbiter.answer(answer(1), clock.now()),
            Err(SessionError::OutOfOrder("an answer"))
        );
        assert_eq!(arbiter.link(), Link::Disconnected);

        let mut arbiter = ready();
        assert_eq!(
            arbiter.hello(&hello(), world(2)),
            Err(SessionError::OutOfOrder("a second hello"))
        );
        assert_eq!(arbiter.link(), Link::Disconnected);
    }

    #[test]
    fn requests_have_increasing_seqs_and_their_budget() {
        let clock = clock();
        let mut arbiter = ready();
        let first = arbiter.request(binding(), BUDGET, clock.now());
        let second = arbiter.request(binding(), Duration::from_millis(50), clock.now());
        assert_eq!(
            first,
            Issued::Send(Request {
                seq: 1,
                budget_ms: 100,
                kind: binding(),
            })
        );
        assert_eq!(second.seq(), 2);
        let Issued::Send(second) = second else {
            panic!("sent")
        };
        assert_eq!(second.budget_ms, 50);
    }

    #[test]
    fn requests_without_a_ready_policy_are_unanswered_and_keep_their_seqs() {
        let clock = clock();
        let mut arbiter = Arbiter::new();
        assert_eq!(
            arbiter.request(binding(), BUDGET, clock.now()),
            Issued::Unanswered { seq: 1 }
        );
        arbiter.connect().unwrap();
        assert_eq!(
            arbiter.request(binding(), BUDGET, clock.now()),
            Issued::Unanswered { seq: 2 }
        );
        assert_eq!(arbiter.next_deadline(), None);
        arbiter.hello(&hello(), world(1)).unwrap();
        assert_eq!(send(&mut arbiter, &clock), 3);
    }

    #[test]
    fn an_answer_by_the_deadline_is_accepted() {
        let clock = clock();
        let mut arbiter = ready();
        let seq = send(&mut arbiter, &clock);
        let deadline = clock.now().checked_add(BUDGET).unwrap();
        assert_eq!(arbiter.next_deadline(), Some(deadline));
        clock.set(deadline);
        assert_eq!(
            arbiter.answer(answer(seq), clock.now()),
            Ok(Some(answer(seq)))
        );
        assert_eq!(arbiter.next_deadline(), None);
        assert_eq!(arbiter.expire(clock.now()), Vec::<u64>::new());
        assert_eq!(arbiter.dropped_answers(), 0);
    }

    #[test]
    fn a_late_answer_is_dropped_and_counted() {
        let clock = clock();
        let mut arbiter = ready();
        let seq = send(&mut arbiter, &clock);
        clock.advance(BUDGET + Duration::from_millis(1));
        assert_eq!(arbiter.answer(answer(seq), clock.now()), Ok(None));
        assert_eq!(arbiter.dropped_answers(), 1);
        assert_eq!(arbiter.next_deadline(), None);
    }

    #[test]
    fn an_expired_request_is_not_answered_later() {
        let clock = clock();
        let mut arbiter = ready();
        let seq = send(&mut arbiter, &clock);
        clock.advance(BUDGET);
        assert_eq!(
            arbiter.expire(clock.now()),
            [seq],
            "the deadline is the last instant"
        );
        assert_eq!(arbiter.answer(answer(seq), clock.now()), Ok(None));
        assert_eq!(arbiter.dropped_answers(), 1);
    }

    #[test]
    fn a_second_answer_and_an_answer_to_no_request_are_dropped_and_counted() {
        let clock = clock();
        let mut arbiter = ready();
        let seq = send(&mut arbiter, &clock);
        assert!(arbiter.answer(answer(seq), clock.now()).unwrap().is_some());
        assert_eq!(arbiter.answer(answer(seq), clock.now()), Ok(None));
        assert_eq!(arbiter.answer(answer(seq + 100), clock.now()), Ok(None));
        assert_eq!(arbiter.answer(answer(0), clock.now()), Ok(None));
        assert_eq!(arbiter.dropped_answers(), 3);
    }

    #[test]
    fn three_misses_in_a_row_make_the_policy_unresponsive_until_it_reconnects() {
        let clock = clock();
        let mut arbiter = ready();
        for missed in 1..=UNRESPONSIVE_AFTER {
            let seq = send(&mut arbiter, &clock);
            clock.advance(BUDGET + Duration::from_millis(1));
            assert_eq!(arbiter.expire(clock.now()), [seq]);
            let expected = if missed < UNRESPONSIVE_AFTER {
                Link::Ready
            } else {
                Link::Unresponsive
            };
            assert_eq!(arbiter.link(), expected, "after {missed} misses");
        }

        let seq = arbiter.request(binding(), BUDGET, clock.now());
        assert!(matches!(seq, Issued::Unanswered { .. }));
        assert_eq!(arbiter.next_deadline(), None);
        assert_eq!(arbiter.connect(), Err(SessionError::Busy));

        arbiter.disconnect();
        arbiter.connect().unwrap();
        let [_, full] = arbiter.hello(&hello(), world(5)).unwrap();
        assert_eq!(full, ToPolicy::FullState(world(5)));
        assert_eq!(arbiter.link(), Link::Ready);
        let seq = send(&mut arbiter, &clock);
        clock.advance(BUDGET + Duration::from_millis(1));
        arbiter.expire(clock.now());
        assert_eq!(arbiter.link(), Link::Ready, "the misses start over");
        let _ = seq;
    }

    #[test]
    fn requests_waiting_when_the_policy_becomes_unresponsive_are_not_answered() {
        let clock = clock();
        let mut arbiter = ready();
        for _ in 0..UNRESPONSIVE_AFTER {
            send(&mut arbiter, &clock);
        }
        clock.advance(Duration::from_millis(10));
        let waiting = send(&mut arbiter, &clock);
        clock.advance(BUDGET - Duration::from_millis(5));
        assert_eq!(arbiter.expire(clock.now()), [1, 2, 3]);
        assert_eq!(arbiter.link(), Link::Unresponsive);
        assert_eq!(arbiter.next_deadline(), None);
        assert_eq!(arbiter.answer(answer(waiting), clock.now()), Ok(None));
        assert_eq!(arbiter.dropped_answers(), 1);
    }

    #[test]
    fn an_answer_in_time_starts_the_misses_over() {
        let clock = clock();
        let mut arbiter = ready();
        for _ in 0..2 * UNRESPONSIVE_AFTER {
            let missed = send(&mut arbiter, &clock);
            let answered = send(&mut arbiter, &clock);
            clock.advance(Duration::from_millis(1));
            assert!(
                arbiter
                    .answer(answer(answered), clock.now())
                    .unwrap()
                    .is_some()
            );
            clock.advance(BUDGET);
            assert_eq!(arbiter.expire(clock.now()), [missed]);
        }
        assert_eq!(arbiter.link(), Link::Ready);
    }

    #[test]
    fn an_answer_received_after_earlier_deadlines_counts_them_first() {
        let clock = clock();
        let mut arbiter = ready();
        let early = send(&mut arbiter, &clock);
        let late = arbiter.request(binding(), BUDGET * 3, clock.now()).seq();
        clock.advance(BUDGET * 2);
        // The first deadline passed unseen: it is missed before the second answer counts.
        assert!(arbiter.answer(answer(late), clock.now()).unwrap().is_some());
        assert_eq!(arbiter.answer(answer(early), clock.now()), Ok(None));
        assert_eq!(arbiter.next_deadline(), None);
    }

    #[test]
    fn the_next_deadline_is_the_earliest_of_any_budget() {
        let clock = clock();
        let mut arbiter = ready();
        let start = clock.now();
        arbiter.request(binding(), BUDGET, start);
        arbiter.request(binding(), BUDGET / 2, start);
        assert_eq!(arbiter.next_deadline(), start.checked_add(BUDGET / 2));
        clock.advance(BUDGET / 2);
        assert_eq!(arbiter.expire(clock.now()), [2]);
        assert_eq!(arbiter.next_deadline(), start.checked_add(BUDGET));
    }

    #[test]
    fn a_disconnect_drops_the_waiting_requests() {
        let clock = clock();
        let mut arbiter = ready();
        let seq = send(&mut arbiter, &clock);
        arbiter.disconnect();
        assert_eq!(arbiter.next_deadline(), None);
        arbiter.connect().unwrap();
        arbiter.hello(&hello(), world(2)).unwrap();
        assert_eq!(arbiter.answer(answer(seq), clock.now()), Ok(None));
        assert_eq!(arbiter.dropped_answers(), 1);
    }
}
