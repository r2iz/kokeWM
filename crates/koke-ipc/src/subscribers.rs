// SPDX-License-Identifier: GPL-3.0-or-later
//! Every subscriber of one kokeWM, within the caps on their number and their bytes
//! (m6-plan 3 の 43).

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::Arc;

use crate::IpcError;
use crate::event::{Event, EventKind, KindSet, Snapshot};
use crate::subscriber_queue::{QueueLimits, SubscriberQueue, SyncCopy, longest_event_line};

/// The caps of [`Subscribers`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SubscriberLimits {
    /// The most subscribers at once.
    pub subscribers: usize,
    /// The budget of the bytes all subscribers hold: their lines in mid-send, their queued
    /// events and the snapshots they send (each shared one once). Past it a new subscription
    /// is refused and a snapshot waits; the queued events are bounded by each
    /// [`QueueLimits::queued`] instead.
    pub bytes: usize,
    /// Each subscriber's queue.
    pub queue: QueueLimits,
}

impl Default for SubscriberLimits {
    /// 16 subscribers, 8 MiB (m6-plan 3 の 43), the default queues.
    fn default() -> Self {
        Self {
            subscribers: 16,
            bytes: 8 << 20,
            queue: QueueLimits::default(),
        }
    }
}

/// A [`Subscribers::subscribe`] refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SubscribeError {
    /// There are as many subscribers as the cap.
    #[error("there are {max} subscribers already")]
    TooMany {
        /// The cap.
        max: usize,
    },
    /// The subscribers hold more bytes than the cap.
    #[error("the subscribers hold more than {max} bytes")]
    OverBudget {
        /// The cap.
        max: usize,
    },
    /// This connection subscribed already.
    #[error("this connection subscribed already")]
    Already,
}

#[derive(Debug)]
struct Member<K> {
    key: K,
    kinds: KindSet,
    queue: SubscriberQueue,
}

/// The subscribers, by the app's key of their connections `K`.
///
/// The app [`publish`](Self::publish)es each event as it happens, calls
/// [`resync`](Self::resync) once per loop iteration with the state then, and writes each
/// subscriber's [`queue`](Self::queue) when its socket takes bytes. A subscriber that lagged
/// gets its snapshot once the bytes all hold leave room for it; until then it waits, and is
/// not cut off.
#[derive(Debug)]
pub struct Subscribers<K> {
    limits: SubscriberLimits,
    members: Vec<Member<K>>,
    /// The revision and the size of the latest copy made for each set of kinds: a waiting
    /// subscriber whose copy did not fit is not made one again at the same revision (at a
    /// later one the state may have shrunk: CP-M6-1 C2-01).
    sizes: BTreeMap<KindSet, (u64, usize)>,
}

impl<K: Copy + Eq + Debug> Subscribers<K> {
    /// None yet.
    pub fn new(limits: SubscriberLimits) -> Self {
        Self {
            limits,
            members: Vec::new(),
            sizes: BTreeMap::new(),
        }
    }

    /// Makes `key` a subscriber of `kinds` (none: all), which waits for its first snapshot.
    pub fn subscribe(&mut self, key: K, kinds: &[EventKind]) -> Result<(), SubscribeError> {
        if self.members.iter().any(|member| member.key == key) {
            return Err(SubscribeError::Already);
        }
        if self.members.len() >= self.limits.subscribers {
            return Err(SubscribeError::TooMany {
                max: self.limits.subscribers,
            });
        }
        if self.bytes() > self.limits.bytes {
            return Err(SubscribeError::OverBudget {
                max: self.limits.bytes,
            });
        }
        self.members.push(Member {
            key,
            kinds: KindSet::picked(kinds),
            queue: SubscriberQueue::new(self.limits.queue),
        });
        Ok(())
    }

    /// Drops `key`'s subscription and what it holds: whether it had one.
    pub fn unsubscribe(&mut self, key: K) -> bool {
        let before = self.members.len();
        self.members.retain(|member| member.key != key);
        self.members.len() < before
    }

    /// Queues `event` for every subscriber of its kind. Fails only for an event too long for a
    /// line.
    pub fn publish(&mut self, event: &Event) -> Result<(), IpcError> {
        let kind = event.kind();
        if !self
            .members
            .iter()
            .any(|member| member.kinds.contains(kind))
        {
            return Ok(());
        }
        let body: Arc<[u8]> = serde_json::to_vec(event).map_err(IpcError::Encode)?.into();
        let max = self.limits.queue.line;
        if longest_event_line(&body) > max {
            return Err(IpcError::TooLong { max });
        }
        for member in &mut self.members {
            if member.kinds.contains(kind) {
                member.queue.push(&body);
            }
        }
        Ok(())
    }

    /// Starts the snapshot of every subscriber that waits for one and fits the bytes left,
    /// made from `snapshot` (called at most once, only if one is due), the state at
    /// `revision`. Those that do not fit wait for the next call; at the same revision their
    /// copies are not made again. A snapshot larger than all the bytes goes out once no
    /// subscriber holds any. Fails only for a state JSON cannot hold.
    pub fn resync(
        &mut self,
        revision: u64,
        snapshot: impl FnOnce() -> Snapshot,
    ) -> Result<(), IpcError> {
        let cap = self.limits.bytes;
        let fits = |held: usize, size: usize| held == 0 || held + size <= cap;
        let mut held = self.bytes();
        let due = self.members.iter().any(|member| {
            member.queue.needs_resync()
                && self
                    .sizes
                    .get(&member.kinds)
                    .is_none_or(|&(made_at, size)| made_at != revision || fits(held, size))
        });
        if !due {
            return Ok(());
        }
        let snapshot = snapshot();
        // The copies made now, and whether one is counted in `held` yet.
        let mut made: Vec<(KindSet, Arc<SyncCopy>, bool)> = Vec::new();
        for member in &mut self.members {
            if !member.queue.needs_resync() {
                continue;
            }
            let at = match made.iter().position(|(kinds, ..)| *kinds == member.kinds) {
                Some(at) => at,
                None => {
                    let copy =
                        SyncCopy::new(revision, &snapshot, member.kinds, &self.limits.queue)?;
                    self.sizes.insert(member.kinds, (revision, copy.len()));
                    made.push((member.kinds, Arc::new(copy), false));
                    made.len() - 1
                }
            };
            let (_, copy, counted) = &mut made[at];
            let size = if *counted { 0 } else { copy.len() };
            if !fits(held, size) {
                continue;
            }
            let before = member.queue.bytes();
            member.queue.start_sync(Arc::clone(copy));
            held += size + (member.queue.bytes() - before);
            *counted = true;
        }
        Ok(())
    }

    /// `key`'s queue, to write.
    pub fn queue(&mut self, key: K) -> Option<&mut SubscriberQueue> {
        self.members
            .iter_mut()
            .find(|member| member.key == key)
            .map(|member| &mut member.queue)
    }

    /// The bytes all subscribers hold, each shared snapshot once.
    pub fn bytes(&self) -> usize {
        let mut copies: Vec<&Arc<SyncCopy>> = Vec::new();
        let mut bytes = 0;
        for member in &self.members {
            bytes += member.queue.bytes();
            if let Some(copy) = member.queue.copy()
                && !copies.iter().any(|seen| Arc::ptr_eq(seen, copy))
            {
                copies.push(copy);
                bytes += copy.len();
            }
        }
        bytes
    }

    /// How many subscribers there are.
    pub fn len(&self) -> usize {
        self.members.len()
    }

    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// Whether one waits for a snapshot.
    pub fn needs_resync(&self) -> bool {
        self.members
            .iter()
            .any(|member| member.queue.needs_resync())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{SubscribeError, SubscriberLimits, Subscribers};
    use crate::event::{CaptureState, Event, EventKind, Focus, Snapshot};
    use crate::subscriber_queue::QueueLimits;
    use crate::subscriber_queue::tests::{Client, snapshot};

    fn limits(bytes: usize) -> SubscriberLimits {
        SubscriberLimits {
            subscribers: 4,
            bytes,
            queue: QueueLimits {
                queued: 1000,
                line: 4096,
                chunk: 1024,
            },
        }
    }

    fn capture(sessions: u32) -> Event {
        Event::Capture(CaptureState {
            active: true,
            sessions,
        })
    }

    #[test]
    fn subscribers_past_the_cap_are_refused() {
        let mut subscribers = Subscribers::new(limits(1 << 20));
        for key in 0..4 {
            subscribers.subscribe(key, &[]).unwrap();
        }
        assert_eq!(
            subscribers.subscribe(4, &[]),
            Err(SubscribeError::TooMany { max: 4 })
        );
        assert_eq!(subscribers.subscribe(0, &[]), Err(SubscribeError::Already));
        assert!(subscribers.unsubscribe(3));
        assert!(!subscribers.unsubscribe(3));
        subscribers.subscribe(4, &[]).unwrap();
        assert_eq!(subscribers.len(), 4);
    }

    #[test]
    fn a_subscriber_past_the_bytes_is_refused() {
        let mut subscribers = Subscribers::new(limits(3000));
        subscribers.subscribe(0, &[]).unwrap();
        subscribers.resync(1, || snapshot(40)).unwrap();
        assert!(subscribers.bytes() > 3000);
        assert_eq!(
            subscribers.subscribe(1, &[]),
            Err(SubscribeError::OverBudget { max: 3000 })
        );
    }

    #[test]
    fn events_reach_the_subscribers_of_their_kind() {
        let mut subscribers = Subscribers::new(limits(1 << 20));
        subscribers.subscribe(0, &[EventKind::Capture]).unwrap();
        subscribers.subscribe(1, &[EventKind::Focus]).unwrap();
        subscribers.subscribe(2, &[]).unwrap();
        subscribers.resync(1, Snapshot::default).unwrap();
        subscribers.publish(&capture(1)).unwrap();
        subscribers
            .publish(&Event::Focus(Focus::default()))
            .unwrap();
        let heard: Vec<usize> = (0..3)
            .map(|key| {
                let mut client = Client::new();
                client.read_all(subscribers.queue(key).unwrap());
                client.events()
            })
            .collect();
        assert_eq!(heard, [1, 1, 2]);
        assert!(subscribers.queue(3).is_none());
    }

    #[test]
    fn subscribers_of_the_same_kinds_share_one_snapshot_counted_once() {
        let mut subscribers = Subscribers::new(limits(1 << 20));
        subscribers.subscribe(0, &[]).unwrap();
        subscribers.subscribe(1, &[]).unwrap();
        subscribers.subscribe(2, &[EventKind::Capture]).unwrap();
        let made = Cell::new(0);
        subscribers
            .resync(1, || {
                made.set(made.get() + 1);
                snapshot(40)
            })
            .unwrap();
        assert_eq!(made.get(), 1);
        assert!(!subscribers.needs_resync());
        let one = serde_json::to_string(&snapshot(40)).unwrap().len();
        let bytes = subscribers.bytes();
        assert!((one..2 * one).contains(&bytes), "{bytes} bytes for {one}");
        for key in 0..3 {
            let mut client = Client::new();
            client.read_all(subscribers.queue(key).unwrap());
            assert_eq!(client.syncs().len(), 1);
        }
        assert_eq!(subscribers.bytes(), 0);
    }

    #[test]
    fn no_snapshot_is_made_when_none_is_due() {
        let mut subscribers = Subscribers::<u32>::new(limits(1 << 20));
        subscribers.resync(1, || panic!("made")).unwrap();
        subscribers.subscribe(0, &[]).unwrap();
        subscribers.resync(1, Snapshot::default).unwrap();
        subscribers.resync(2, || panic!("made")).unwrap();
    }

    /// m6-plan 3 の 43's note of CP-M6-0: while the bytes left do not fit a snapshot, the
    /// subscriber that lagged waits, and is not cut off.
    #[test]
    fn a_lagged_subscriber_waits_for_room_then_syncs() {
        let mut subscribers = Subscribers::new(limits(8000));
        subscribers.subscribe(0, &[]).unwrap();
        // Other kinds than 0's: a copy of its own.
        subscribers
            .subscribe(1, &[EventKind::Toplevels, EventKind::Capture])
            .unwrap();
        subscribers.resync(1, Snapshot::default).unwrap();
        let mut zero = Client::new();
        let mut one = Client::new();
        zero.read_all(subscribers.queue(0).unwrap());
        one.read_all(subscribers.queue(1).unwrap());
        // Neither reads: both lag.
        for n in 0..40 {
            subscribers.publish(&capture(n)).unwrap();
        }
        assert!(subscribers.queue(0).unwrap().needs_resync());
        assert!(subscribers.queue(1).unwrap().needs_resync());
        // Two copies do not fit: 0 syncs, 1 waits.
        subscribers.resync(2, || snapshot(40)).unwrap();
        assert!(!subscribers.queue(0).unwrap().needs_resync());
        assert!(subscribers.queue(1).unwrap().needs_resync(), "it waits");
        assert!(subscribers.bytes() <= 8000);
        subscribers
            .resync(2, || panic!("made again at the same revision"))
            .unwrap();
        assert!(subscribers.queue(1).unwrap().needs_resync(), "it waits");
        // 0 reads: room is left, and 1 syncs.
        zero.read_all(subscribers.queue(0).unwrap());
        subscribers.resync(4, || snapshot(41)).unwrap();
        assert!(!subscribers.needs_resync());
        one.read_all(subscribers.queue(1).unwrap());
        assert_eq!(zero.lags(), [40]);
        assert_eq!(one.lags(), [40]);
        assert_eq!(one.syncs().len(), 2);
    }

    /// CP-M6-1 C2-01: the size a waiting subscriber's copy had is the size at its revision;
    /// once the state shrinks it syncs, though another subscriber holds its copy unread.
    #[test]
    fn a_waiting_subscriber_syncs_a_smaller_state_while_another_holds_its_copy() {
        let mut subscribers = Subscribers::new(limits(8000));
        subscribers.subscribe(0, &[]).unwrap();
        subscribers
            .subscribe(1, &[EventKind::Toplevels, EventKind::Capture])
            .unwrap();
        subscribers.resync(1, Snapshot::default).unwrap();
        let mut one = Client::new();
        Client::new().read_all(subscribers.queue(0).unwrap());
        one.read_all(subscribers.queue(1).unwrap());
        for n in 0..40 {
            subscribers.publish(&capture(n)).unwrap();
        }
        subscribers.resync(2, || snapshot(40)).unwrap();
        assert!(subscribers.queue(1).unwrap().needs_resync(), "it waits");
        // 0 never reads; the state shrinks.
        let made = Cell::new(0);
        subscribers
            .resync(3, || {
                made.set(made.get() + 1);
                snapshot(1)
            })
            .unwrap();
        assert_eq!(made.get(), 1);
        assert!(
            !subscribers.queue(1).unwrap().needs_resync(),
            "it syncs the smaller state"
        );
        one.read_all(subscribers.queue(1).unwrap());
        assert_eq!(one.syncs().last(), Some(&&snapshot(1)));
    }

    #[test]
    fn a_snapshot_over_all_the_bytes_goes_out_when_nothing_else_is_held() {
        let mut subscribers = Subscribers::new(limits(2000));
        subscribers.subscribe(0, &[]).unwrap();
        subscribers.resync(1, || snapshot(40)).unwrap();
        assert!(!subscribers.needs_resync());
        let mut client = Client::new();
        client.read_all(subscribers.queue(0).unwrap());
        assert_eq!(client.syncs().len(), 1);
    }

    #[test]
    fn a_subscriber_gone_holds_nothing() {
        let mut subscribers = Subscribers::new(limits(1 << 20));
        subscribers.subscribe(0, &[]).unwrap();
        subscribers.subscribe(1, &[]).unwrap();
        subscribers.resync(1, || snapshot(40)).unwrap();
        for n in 0..5 {
            subscribers.publish(&capture(n)).unwrap();
        }
        assert!(subscribers.unsubscribe(0));
        assert!(subscribers.unsubscribe(1));
        assert_eq!(subscribers.bytes(), 0);
        assert!(subscribers.is_empty());
    }
}
