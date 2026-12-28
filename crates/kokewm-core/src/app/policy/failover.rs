// SPDX-License-Identifier: GPL-3.0-or-later
//! The answers in the primary policy's stead (m2-plan 3.11, 3.12): when a request is made,
//! the fallback policy (FloatingPolicy) answers it at once from the same world, and that
//! answer is kept with the request's deadline (`super::budget`). The primary's answer wins
//! if it comes by the deadline (when its port received it, not when the loop polls);
//! otherwise the kept answer is applied then, and a late primary answer is dropped. The
//! commands the primary sent just ahead of an answer (those it decided along with it, the
//! C# host's `TakeCommands`) are its own and apply as they come, even when that answer is
//! late (ADR-018). An answer of another kind than the request's (a placement for an
//! activation, say: a primary that breaks the contract) is as none: the kept answer is
//! applied at once instead.
//!
//! While the primary does not answer (no policy process is connected, or it stopped
//! answering), the fallback is the policy: it answers at once, its commands on events are
//! applied, and the requests the primary had not answered are answered in its stead at
//! once. The fallback hands over (`Policy::handover`) whenever the primary starts or stops
//! answering.
//!
//! A binding's callback is the policy's that declared it ([`Addressee`]): FloatingPolicy's
//! own bindings are answered by it at once, and nothing is done in the stead of a primary
//! that does not answer its bindings (m2-plan 3.5).
//!
//! The user may hand the policy over to the fallback and back ([`Failover::toggle_fallback`]):
//! meanwhile the primary is as one that does not answer, and what it sends is dropped, but
//! for the commands it sends on its own, which come as [`Decision::Held`] (their
//! declarations are kept for when it is handed back: ADR-022 decision 15), the images it
//! declares, and its welcome.
//!
//! From version 2 of the contract, the commands the primary decided along with an answer
//! come in it, and go with it: an answer of another kind is dropped with them, and kokeWM
//! tells the primary so ([`Decision::Dropped`]). A request the primary's version does not
//! have is answered in its stead at once.

use std::collections::VecDeque;

use koke_policy::Policy;
use koke_policy::contract::{Event, Reply, Request, RequestKind, World};
use koke_policy::session::PROTOCOL_VERSION;
use koke_time::MonoTime;

use super::{Decision, PolicyPort, RequestId, budget};

/// Which policy a request is for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Addressee {
    /// The primary; the fallback answers in its stead when it is late or away (a new
    /// window's placement, an activation).
    Primary,
    /// The primary alone: nothing is done in its stead (a binding it declared).
    PrimaryAlone,
    /// The fallback alone, at once (a binding it declared).
    Fallback,
}

/// One request the primary was sent and has not answered yet.
#[derive(Debug)]
struct Pending {
    id: RequestId,
    /// The primary's own number of the request.
    primary: RequestId,
    deadline: MonoTime,
    /// What is done in the primary's stead at the deadline.
    stead: Reply,
}

/// A [`PolicyPort`] that answers in its primary's stead: see the module documentation.
/// It numbers the requests itself.
pub(crate) struct Failover<P, F> {
    primary: P,
    fallback: F,
    /// The number of the latest request.
    seq: u64,
    /// The requests the primary was sent, by deadline.
    pending: Vec<Pending>,
    /// What the fallback decided in the primary's stead, or alone, with when; applied by
    /// the next poll, in order.
    stead: VecDeque<(MonoTime, Decision)>,
    /// Whether the primary answered at the latest look.
    primary_answering: bool,
    /// The latest time the port was told of: what the fallback decides on an event, which
    /// comes without a time, is decided by then.
    latest: MonoTime,
    /// The user handed the policy over to the fallback.
    handed_over: bool,
}

impl<P: PolicyPort, F: Policy> Failover<P, F> {
    /// `primary`, with `fallback` answering in its stead.
    pub(crate) fn new(primary: P, fallback: F) -> Self {
        Self {
            primary_answering: primary.answering(),
            primary,
            fallback,
            seq: 0,
            pending: Vec::new(),
            stead: VecDeque::new(),
            latest: MonoTime::ORIGIN,
            handed_over: false,
        }
    }

    /// Hands the policy over to the fallback, or back to the primary: returns whether the
    /// fallback decides now.
    pub(crate) fn toggle_fallback(&mut self) -> bool {
        self.handed_over = !self.handed_over;
        self.handed_over
    }

    /// Whether the primary decides now: it answers, and the policy is not handed over to
    /// the fallback.
    pub(crate) fn primary_decides(&self) -> bool {
        self.primary.answering() && !self.handed_over
    }

    /// Whether the user handed the policy over to the fallback.
    pub(crate) fn handed_over(&self) -> bool {
        self.handed_over
    }

    /// The primary policy's port.
    pub(crate) fn primary(&self) -> &P {
        &self.primary
    }

    /// The primary policy's port.
    pub(crate) fn primary_mut(&mut self) -> &mut P {
        &mut self.primary
    }

    /// Sends a request of `kind`, made with `world` at `now`, to `addressee` (see
    /// [`PolicyPort::request`]).
    pub(crate) fn request_to(
        &mut self,
        addressee: Addressee,
        kind: RequestKind,
        world: &World,
        now: MonoTime,
    ) -> RequestId {
        self.latest = self.latest.max(now);
        self.follow_primary();
        self.seq += 1;
        let id = RequestId(self.seq);
        let budget = budget(&kind);
        let request = Request {
            seq: id.0,
            budget_ms: u32::try_from(budget.as_millis()).unwrap_or(u32::MAX),
            kind,
        };
        let stead = match addressee {
            Addressee::Primary | Addressee::Fallback => self.fallback.decide(world, &request),
            Addressee::PrimaryAlone => Reply::Commands(Vec::new()),
        };
        if addressee == Addressee::Fallback
            || !self.primary_answering
            || !self.primary.takes(&request.kind)
        {
            self.stead.push_back((now, stead_reply(id, stead)));
            return id;
        }
        let primary = self.primary.request(request.kind, world, now);
        let deadline = now
            .checked_add(budget)
            .expect("a deadline within the monotonic clock's range");
        let at = self.pending.partition_point(|p| p.deadline <= deadline);
        self.pending.insert(
            at,
            Pending {
                id,
                primary,
                deadline,
                stead,
            },
        );
        id
    }

    /// Notes whether the primary answers now; when that changed, the fallback hands over,
    /// and the requests the primary was sent and stopped answering are due at once.
    /// Returns whether it changed.
    fn follow_primary(&mut self) -> bool {
        let answering = self.primary_decides();
        if answering == self.primary_answering {
            return false;
        }
        self.primary_answering = answering;
        if answering {
            tracing::info!("the policy host decides");
        } else {
            tracing::info!("FloatingPolicy decides in the policy host's stead");
        }
        self.fallback.handover();
        if !answering {
            let latest = self.latest;
            for pending in &mut self.pending {
                pending.deadline = pending.deadline.min(latest);
            }
        }
        true
    }

    /// Adds what the primary decided by `by` to `out`, but for the answers to requests that
    /// were answered in its stead already, with the requests' own numbers (and the kept
    /// answer for one of another kind, whose own is dropped); while the policy is handed
    /// over, only what it was told (its welcome, the whole world) and its own commands, held.
    fn primary_decided(&mut self, by: MonoTime, out: &mut Vec<Decision>) {
        let mut decided = Vec::new();
        self.primary.poll(by, &mut decided);
        for decision in decided {
            if self.handed_over {
                match decision {
                    Decision::Commands { commands, version } => {
                        out.push(Decision::Held { commands, version });
                    }
                    told @ (Decision::Welcomed { .. } | Decision::Resynced) => out.push(told),
                    // The store keeps them while the policy is handed over (ADR-022
                    // decision 14).
                    image @ Decision::Image(_) => out.push(image),
                    // The table keeps them (the declarations that name them are held).
                    shader @ Decision::Shader(_) => out.push(shader),
                    _ => {}
                }
                continue;
            }
            match decision {
                Decision::Reply {
                    id,
                    reply,
                    along,
                    host,
                } => {
                    let Some(at) = self.pending.iter().position(|p| p.primary == id) else {
                        continue;
                    };
                    let pending = self.pending.remove(at);
                    if std::mem::discriminant(&reply) == std::mem::discriminant(&pending.stead) {
                        out.push(Decision::Reply {
                            id: pending.id,
                            reply,
                            along,
                            host,
                        });
                        continue;
                    }
                    tracing::warn!(
                        request = pending.id.0,
                        "the policy answered a request with a reply of another kind"
                    );
                    if let Some(host) = host {
                        out.push(Decision::Dropped { seq: host.seq });
                    }
                    out.push(stead_reply(pending.id, pending.stead));
                }
                decision => out.push(decision),
            }
        }
    }

    /// Adds what was decided in the primary's stead at the times `due` takes to `out`.
    fn stead_decided(&mut self, due: impl Fn(MonoTime) -> bool, out: &mut Vec<Decision>) {
        while let Some((at, _)) = self.stead.front()
            && due(*at)
        {
            let (_, decision) = self.stead.pop_front().expect("a front decision");
            out.push(decision);
        }
    }
}

impl<P: PolicyPort, F: Policy> PolicyPort for Failover<P, F> {
    /// Sends the request to the primary, with the fallback answering in its stead.
    fn request(&mut self, kind: RequestKind, world: &World, now: MonoTime) -> RequestId {
        self.request_to(Addressee::Primary, kind, world, now)
    }

    /// The fallback learns of `ev` too (it keeps its own interaction state); its commands
    /// are applied only while the primary does not answer. The policy that is told of `ev` is
    /// the primary alone.
    fn notify(&mut self, ev: Event, world: &World) -> bool {
        self.follow_primary();
        let commands = self.fallback.notify(world, &ev);
        if self.primary_answering {
            return self.primary.notify(ev, world);
        }
        if !commands.is_empty() {
            self.stead.push_back((
                self.latest,
                Decision::Commands {
                    commands,
                    version: PROTOCOL_VERSION,
                },
            ));
        }
        false
    }

    /// Goes through the deadlines that passed by `now` in order, each with what the primary
    /// decided by it, so that an answer that came after its deadline is late however late
    /// the loop polls. What was decided in the primary's stead comes in the order of its
    /// times, after the answers due at the same time (the requests made earlier).
    fn poll(&mut self, now: MonoTime, out: &mut Vec<Decision>) {
        self.latest = self.latest.max(now);
        loop {
            self.follow_primary();
            let due = self
                .pending
                .first()
                .map(|p| p.deadline)
                .filter(|&deadline| deadline <= now);
            let by = due.unwrap_or(now);
            self.primary_decided(by, out);
            if self.follow_primary() {
                // The primary stopped answering while it was polled: what it was sent is
                // due at once.
                continue;
            }
            let Some(deadline) = due else {
                self.stead_decided(|at| at <= now, out);
                break;
            };
            self.stead_decided(|at| at < deadline, out);
            let expired = self.pending.partition_point(|p| p.deadline <= deadline);
            out.extend(self.pending.drain(..expired).map(|p| {
                tracing::info!(
                    request = p.id.0,
                    "the policy did not answer a request in time"
                );
                stead_reply(p.id, p.stead)
            }));
        }
    }

    fn next_deadline(&self) -> Option<MonoTime> {
        [
            self.primary.next_deadline(),
            self.pending.first().map(|p| p.deadline),
            self.stead.front().map(|(at, _)| *at),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// The fallback always answers.
    fn answering(&self) -> bool {
        true
    }
}

/// The fallback's `reply` to request `id`, in the primary's stead or its own.
fn stead_reply(id: RequestId, reply: Reply) -> Decision {
    Decision::Reply {
        id,
        reply,
        along: Vec::new(),
        host: None,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use koke_policy::contract::{
        ActivationToken, CallbackId, Command, DecorationMode, Event, ManageHints, ManageReply,
        OwnerKind, Point, PolicyWindowId, Rect, Reply, Request, RequestKind, WindowInfo,
        WindowState, World,
    };
    use koke_policy::{FloatingPolicy, Policy};
    use koke_time::MonoTime;

    use super::{Addressee, Failover};
    use crate::app::policy::{Answered, Decision, PolicyPort, RequestId};

    /// The fallback's answer `reply` to request `id`.
    fn stead(id: RequestId, reply: Reply) -> Decision {
        Decision::Reply {
            id,
            reply,
            along: Vec::new(),
            host: None,
        }
    }

    /// The primary's answer `reply` to request `id`, its own `seq`.
    fn hosted(id: RequestId, seq: u64, reply: Reply) -> Decision {
        Decision::Reply {
            id,
            reply,
            along: Vec::new(),
            host: Some(Answered { seq, version: 2 }),
        }
    }

    /// Commands of the latest version.
    fn commands(commands: Vec<Command>) -> Decision {
        Decision::Commands {
            commands,
            version: 2,
        }
    }

    /// The fallback's commands, of the latest version.
    fn fallback_commands(commands: Vec<Command>) -> Decision {
        Decision::Commands {
            commands,
            version: super::PROTOCOL_VERSION,
        }
    }

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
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

    fn manage() -> RequestKind {
        RequestKind::Manage {
            id: PolicyWindowId {
                index: 0,
                generation: 0,
            },
            hints: ManageHints {
                app_id: String::new(),
                title: String::new(),
                parent: None,
                size: None,
                min_size: None,
                max_size: None,
                requested: WindowState::Normal,
                modal: false,
                toplevel_tag: String::new(),
                toplevel_description: String::new(),
            },
            pointer: None,
        }
    }

    fn binding(n: u32) -> RequestKind {
        RequestKind::Binding {
            callback: CallbackId(n),
            pointer: None,
        }
    }

    fn activate() -> RequestKind {
        RequestKind::Activate {
            id: PolicyWindowId {
                index: 1,
                generation: 0,
            },
            token: Some(ActivationToken {
                from_focused: true,
                from_press: false,
            }),
            source: None,
            mode: None,
        }
    }

    fn placed(x: f64) -> Reply {
        Reply::Manage(ManageReply {
            x,
            y: 0.0,
            size: None,
            state: WindowState::Normal,
            focus: true,
            decoration: DecorationMode::Client,
            open: None,
            group: None,
            tiled: koke_policy::contract::TiledEdges::NONE,
        })
    }

    fn spawn(n: usize) -> Command {
        Command::Spawn {
            argv: vec![n.to_string()],
        }
    }

    /// A primary policy whose decisions come when the test says, numbering its requests
    /// from 100; it answers while `answering` holds.
    struct Scripted {
        sent: Vec<(RequestId, RequestKind)>,
        notified: Vec<Event>,
        due: Vec<(MonoTime, Decision)>,
        answering: Rc<Cell<bool>>,
    }

    impl Scripted {
        fn new(answering: bool) -> Self {
            Self {
                sent: Vec::new(),
                notified: Vec::new(),
                due: Vec::new(),
                answering: Rc::new(Cell::new(answering)),
            }
        }

        /// The primary's number of the `n`th request it was sent.
        fn id(&self, n: usize) -> RequestId {
            self.sent[n].0
        }

        /// Answers its `n`th request with `reply`, received at `ms`.
        fn answer(&mut self, n: usize, ms: u64, reply: Reply) {
            let id = self.id(n);
            let host = Some(Answered {
                seq: id.0,
                version: 2,
            });
            self.due.push((
                at(ms),
                Decision::Reply {
                    id,
                    reply,
                    along: Vec::new(),
                    host,
                },
            ));
        }
    }

    impl PolicyPort for Scripted {
        fn request(&mut self, kind: RequestKind, _world: &World, _now: MonoTime) -> RequestId {
            let id = RequestId(self.sent.len() as u64 + 100);
            self.sent.push((id, kind));
            id
        }

        fn notify(&mut self, ev: Event, _world: &World) -> bool {
            self.notified.push(ev);
            true
        }

        fn poll(&mut self, now: MonoTime, out: &mut Vec<Decision>) {
            let (ready, later) = self.due.drain(..).partition(|(t, _)| *t <= now);
            self.due = later;
            out.extend(ready.into_iter().map(|(_, decision)| decision));
        }

        fn next_deadline(&self) -> Option<MonoTime> {
            self.due.iter().map(|(t, _)| *t).min()
        }

        fn answering(&self) -> bool {
            self.answering.get()
        }
    }

    /// Places every window at the world's serial, so that a test sees which world it
    /// answered from; answers callback `n` with a spawn of `n`; wants a program started
    /// after every event; counts its handovers.
    #[derive(Default)]
    struct AtSerial {
        events: usize,
        handovers: usize,
    }

    impl Policy for AtSerial {
        fn decide(&mut self, world: &World, request: &Request) -> Reply {
            match request.kind {
                RequestKind::Manage { .. } => placed(world.serial as f64),
                RequestKind::Binding { callback, .. } => {
                    Reply::Commands(vec![spawn(callback.0 as usize)])
                }
                RequestKind::Activate { .. }
                | RequestKind::ActivateGroup { .. }
                | RequestKind::Toplevel(_) => Reply::Allow(false),
            }
        }

        fn notify(&mut self, _world: &World, _event: &Event) -> Vec<Command> {
            self.events += 1;
            vec![spawn(1000 + self.events)]
        }

        fn handover(&mut self) {
            self.handovers += 1;
        }
    }

    fn failover() -> Failover<Scripted, AtSerial> {
        Failover::new(Scripted::new(true), AtSerial::default())
    }

    fn polled(f: &mut Failover<Scripted, AtSerial>, ms: u64) -> Vec<Decision> {
        let mut out = Vec::new();
        f.poll(at(ms), &mut out);
        out
    }

    #[test]
    fn an_answer_in_time_wins() {
        let mut f = failover();
        let id = f.request(manage(), &world(7), at(0));
        f.primary.answer(0, 30, placed(500.0));

        assert_eq!(f.next_deadline(), Some(at(30)));
        assert_eq!(polled(&mut f, 30), [hosted(id, 100, placed(500.0))]);
        assert_eq!(f.next_deadline(), None, "nothing is pending");
        assert_eq!(polled(&mut f, 1000), []);
    }

    #[test]
    fn a_late_policy_is_answered_for_from_the_same_world() {
        let mut f = failover();
        let id = f.request(manage(), &world(7), at(10));
        f.primary.answer(0, 500, placed(500.0));

        assert_eq!(f.next_deadline(), Some(at(110)));
        assert_eq!(polled(&mut f, 109), []);
        assert_eq!(
            polled(&mut f, 110),
            [stead(id, placed(7.0))],
            "the fallback's answer, from the world of the request"
        );
        assert_eq!(polled(&mut f, 500), [], "the late answer is dropped");
    }

    /// The loop polls late (it was busy): an answer that came after the deadline is late
    /// even though it is there by the first poll.
    #[test]
    fn an_answer_after_the_deadline_is_late_however_late_the_poll() {
        let mut f = failover();
        let id = f.request(manage(), &world(7), at(0));
        f.primary.answer(0, 300, placed(500.0));

        assert_eq!(polled(&mut f, 500), [stead(id, placed(7.0))]);
    }

    /// B9-02: an answer of another kind than its request's (a host that breaks the
    /// contract) is as none: the answer kept for the request is applied in its stead at
    /// once, without waiting for the deadline.
    #[test]
    fn an_answer_of_another_kind_is_answered_in_its_stead() {
        let mut f = failover();
        let new_window = f.request(manage(), &world(7), at(0));
        let activation = f.request(activate(), &world(7), at(0));
        let callback = f.request_to(Addressee::PrimaryAlone, binding(3), &world(7), at(0));
        f.primary.answer(0, 10, Reply::Allow(true));
        f.primary.answer(1, 10, Reply::Commands(vec![spawn(1)]));
        f.primary.answer(2, 10, Reply::Allow(true));

        assert_eq!(
            polled(&mut f, 10),
            [
                Decision::Dropped { seq: 100 },
                stead(new_window, placed(7.0)),
                Decision::Dropped { seq: 101 },
                stead(activation, Reply::Allow(false)),
                Decision::Dropped { seq: 102 },
                stead(callback, Reply::Commands(Vec::new())),
            ]
        );
        assert_eq!(f.next_deadline(), None, "nothing is pending");
    }

    #[test]
    fn an_answer_at_the_deadline_is_in_time() {
        let mut f = failover();
        let id = f.request(manage(), &world(7), at(0));
        f.primary.answer(0, 100, placed(500.0));

        assert_eq!(polled(&mut f, 400), [hosted(id, 100, placed(500.0))]);
    }

    /// Decisions come out in the order they were made, the fallback's at its deadline.
    #[test]
    fn a_late_poll_keeps_the_order_of_the_decisions() {
        let mut f = failover();
        let id = f.request(manage(), &world(7), at(0));
        f.primary.due.extend([
            (at(50), commands(vec![spawn(1)])),
            (at(200), commands(vec![spawn(2)])),
        ]);
        f.primary.answer(0, 300, placed(500.0));

        assert_eq!(
            polled(&mut f, 500),
            [
                commands(vec![spawn(1)]),
                stead(id, placed(7.0)),
                commands(vec![spawn(2)]),
            ]
        );
    }

    /// Two windows, the first in front and focused.
    fn two_windows() -> World {
        let window = |index: u32| WindowInfo {
            id: PolicyWindowId {
                index,
                generation: 0,
            },
            app_id: String::new(),
            title: String::new(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            output: None,
            state: WindowState::Normal,
            minimized: false,
            hidden_by_policy: false,
            parent: None,
            home: None,
            tag: String::new(),
            group: None,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        };
        World {
            windows: vec![window(1), window(2)],
            stack: vec![window(1).id, window(2).id],
            window_focus: Some(window(1).id),
            keyboard_owner_kind: OwnerKind::Window,
            ..world(1)
        }
    }

    /// CP-M2-1 F2: the callbacks of the host's bindings are the host's, which the fallback
    /// cannot read (FloatingPolicy's own callbacks are small numbers too, and would cycle
    /// the windows on the host's key). A late answer to the host's binding is no commands,
    /// the fallback is not asked (its cycle state stays), and the host's answer after the
    /// deadline is dropped: the key does nothing (m2-plan 3.5).
    #[test]
    fn a_late_binding_does_nothing() {
        let mut f = Failover::new(Scripted::new(true), FloatingPolicy::new());
        let id = f.request_to(Addressee::PrimaryAlone, binding(1), &two_windows(), at(0));

        let mut out = Vec::new();
        f.poll(at(50), &mut out);
        assert_eq!(out, [stead(id, Reply::Commands(Vec::new()))]);
        f.primary.answer(0, 60, Reply::Commands(Vec::new()));
        let mut late = Vec::new();
        f.poll(at(100), &mut late);
        assert_eq!(late, [], "the host's late answer is dropped");

        // FloatingPolicy's own Alt+Tab still starts from the first window: the host's
        // binding did not move its cycle.
        let own = f.request_to(Addressee::Fallback, binding(1), &two_windows(), at(100));
        let mut cycled = Vec::new();
        f.poll(at(100), &mut cycled);
        let [Decision::Reply { id, reply, .. }] = cycled.as_slice() else {
            panic!("one answer: {cycled:?}");
        };
        let fresh = FloatingPolicy::new().decide(
            &two_windows(),
            &Request {
                seq: 1,
                budget_ms: 50,
                kind: binding(1),
            },
        );
        assert_ne!(fresh, Reply::Commands(Vec::new()), "Alt+Tab cycles");
        assert_eq!((*id, reply), (own, &fresh), "the cycle starts afresh");
    }

    /// Each kind of request has its budget: a binding 50 ms, the others 100 ms.
    #[test]
    fn requests_and_events_reach_the_primary_and_its_commands_pass() {
        let mut f = failover();
        let activate = RequestKind::Activate {
            id: PolicyWindowId {
                index: 1,
                generation: 0,
            },
            token: Some(ActivationToken {
                from_focused: true,
                from_press: false,
            }),
            source: None,
            mode: None,
        };
        let first = f.request(activate.clone(), &world(1), at(0));
        let second = f.request(binding(3), &world(1), at(20));
        f.notify(Event::ModifiersReleased, &world(2));
        let raise = Command::Raise {
            id: PolicyWindowId {
                index: 1,
                generation: 0,
            },
        };
        f.primary.due.push((at(60), commands(vec![raise.clone()])));

        assert_eq!(
            f.primary.sent,
            [(f.primary.id(0), activate), (f.primary.id(1), binding(3))]
        );
        assert_eq!(f.primary.notified, [Event::ModifiersReleased]);
        assert_eq!(f.fallback.events, 1, "the fallback follows the events");
        assert_eq!(f.next_deadline(), Some(at(60)));
        assert_eq!(
            polled(&mut f, 70),
            [
                commands(vec![raise]),
                stead(second, Reply::Commands(vec![spawn(3)])),
            ],
            "the binding's budget is 50 ms; the fallback's commands on the event are not applied"
        );
        assert_eq!(f.next_deadline(), Some(at(100)));
        assert_eq!(polled(&mut f, 100), [stead(first, Reply::Allow(false))]);
    }

    /// The requests are the failover's: their numbers are its own, whatever the primary
    /// numbers them.
    #[test]
    fn the_failover_numbers_the_requests() {
        let mut f = failover();
        let first = f.request(manage(), &world(1), at(0));
        let second = f.request(manage(), &world(1), at(0));
        f.primary.answer(1, 10, placed(2.0));
        f.primary.answer(0, 20, placed(1.0));

        assert_eq!((first, second), (RequestId(1), RequestId(2)));
        assert_eq!(
            polled(&mut f, 20),
            [
                hosted(second, 101, placed(2.0)),
                hosted(first, 100, placed(1.0)),
            ]
        );
    }

    /// While the primary does not answer, the fallback is the policy: it answers at once,
    /// and its commands on events are applied; the primary is asked and told nothing.
    #[test]
    fn the_fallback_answers_at_once_while_the_primary_does_not() {
        let mut f = Failover::new(Scripted::new(false), AtSerial::default());
        let id = f.request(manage(), &world(4), at(10));
        f.notify(Event::ModifiersReleased, &world(5));

        assert_eq!(f.next_deadline(), Some(at(10)), "due at once");
        assert_eq!(
            polled(&mut f, 10),
            [stead(id, placed(4.0)), fallback_commands(vec![spawn(1001)]),]
        );
        assert!(f.primary.sent.is_empty());
        assert!(f.primary.notified.is_empty());
        assert_eq!(f.next_deadline(), None);
    }

    /// The primary goes away with requests unanswered: they are answered in its stead at
    /// once, except what it answered before it went; the fallback hands over each time the
    /// primary goes or comes back.
    #[test]
    fn requests_the_primary_left_unanswered_are_answered_at_once() {
        let mut f = failover();
        let answering = f.primary.answering.clone();
        let first = f.request(manage(), &world(1), at(0));
        let second = f.request(manage(), &world(2), at(10));
        f.primary.answer(0, 15, placed(100.0));

        answering.set(false);
        assert_eq!(
            polled(&mut f, 20),
            [
                hosted(first, 100, placed(100.0)),
                stead(second, placed(2.0)),
            ]
        );
        assert_eq!(f.fallback.handovers, 1);
        assert_eq!(f.next_deadline(), None);

        answering.set(true);
        let third = f.request(manage(), &world(3), at(30));
        assert_eq!(f.fallback.handovers, 2, "handed back");
        assert_eq!(f.primary.sent.len(), 3, "the primary is asked again");
        assert_eq!(polled(&mut f, 129), []);
        assert_eq!(polled(&mut f, 130), [stead(third, placed(3.0))]);
    }

    /// The primary stops answering while it is polled (it is cut then): its requests are
    /// due at once, not at their deadlines.
    #[test]
    fn a_primary_that_stops_answering_while_polled_is_answered_for_at_once() {
        let mut f = failover();
        let id = f.request(manage(), &world(1), at(0));
        f.primary.due.push((at(5), commands(Vec::new())));
        let answering = f.primary.answering.clone();
        answering.set(false);

        assert_eq!(
            polled(&mut f, 5),
            [commands(Vec::new()), stead(id, placed(1.0)),]
        );
    }

    /// Handed over, the primary is as away: asked and told nothing, its decisions dropped (not that
    /// it was sent the whole world),
    /// what it was sent answered in its stead at once; handed back, it is asked again.
    #[test]
    fn a_policy_handed_over_is_as_away_until_handed_back() {
        let mut f = failover();
        let sent = f.request(manage(), &world(1), at(0));
        f.primary.answer(0, 5, placed(100.0));
        f.primary.due.push((at(5), commands(vec![spawn(1)])));
        f.primary.due.push((at(5), Decision::Resynced));

        assert!(f.toggle_fallback());
        let new = f.request(manage(), &world(2), at(10));
        f.notify(Event::ModifiersReleased, &world(3));
        assert_eq!(
            polled(&mut f, 10),
            [
                Decision::Held {
                    commands: vec![spawn(1)],
                    version: 2,
                },
                Decision::Resynced,
                stead(sent, placed(1.0)),
                stead(new, placed(2.0)),
                fallback_commands(vec![spawn(1001)]),
            ]
        );
        assert_eq!(f.primary.sent.len(), 1);
        assert!(f.primary.notified.is_empty());
        assert_eq!(f.fallback.handovers, 1);

        assert!(!f.toggle_fallback());
        f.request(manage(), &world(4), at(20));
        assert_eq!(f.primary.sent.len(), 2, "asked again");
        assert_eq!(f.fallback.handovers, 2);
    }

    /// A binding is answered by the policy that declared it: the fallback's at once,
    /// whatever the primary does; the primary's by it alone, with nothing done in its stead
    /// when it is late or away.
    #[test]
    fn a_binding_is_answered_by_the_policy_that_declared_it() {
        let mut f = failover();
        let own = f.request_to(Addressee::Fallback, binding(1), &world(1), at(0));
        let theirs = f.request_to(Addressee::PrimaryAlone, binding(2), &world(1), at(0));

        assert_eq!(f.primary.sent, [(f.primary.id(0), binding(2))]);
        assert_eq!(
            polled(&mut f, 0),
            [stead(own, Reply::Commands(vec![spawn(1)]))]
        );
        assert_eq!(
            polled(&mut f, 50),
            [stead(theirs, Reply::Commands(Vec::new()))],
            "late: nothing in its stead"
        );

        f.primary.answering.set(false);
        let away = f.request_to(Addressee::PrimaryAlone, binding(2), &world(1), at(60));
        assert_eq!(
            polled(&mut f, 60),
            [stead(away, Reply::Commands(Vec::new()))],
            "away: swallowed at once"
        );
    }
}
