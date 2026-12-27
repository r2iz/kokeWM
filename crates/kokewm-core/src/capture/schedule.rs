// SPDX-License-Identifier: GPL-3.0-or-later
//! When each capture sink takes a frame (ADR-010 decision 4).
//!
//! - A sink paced by an interval (a PipeWire stream) takes its first frame at once, then
//!   one at each deadline (a quarter interval early is on time) once its source changed (a frame of its output was submitted:
//!   [`CaptureScheduler::source_changed`]): the deadline steps by the interval while the
//!   frames keep up, and starts again from the frame's time once a frame came an interval or
//!   more late (`late`). While its source shows nothing new, it gets the last contents again
//!   every [`IDLE_RESEND`]. A frame the drawer found nothing new for
//!   ([`CaptureScheduler::unchanged`]) waits for the next change.
//! - A sink that asks for each frame (an image-copy session, a one-shot screenshot) takes
//!   the first frame it asks for at once, and each later one once its source changed.
//!
//! A sink that is due on a change takes a frame only if its source changed since the
//! sink's last frame, which the drawer knows ([`Due::Changed`]); the first frame and an
//! idle resend are drawn whatever changed ([`Due::Always`]). A due frame that finds no
//! target free is missed (`missed`): the sink tries again an interval later, or once a
//! target is freed ([`CaptureScheduler::freed`]), and what changed is drawn by its next
//! frame.
//!
//! [`CaptureScheduler::next_deadline`] is when the earliest paced sink becomes due, which
//! the backends wake for: never in the past while a sink cannot take a frame, so that a
//! source that shows nothing new or a stream without a free buffer sets no timer that
//! fires again at once.

use std::collections::HashMap;
use std::time::Duration;

use koke_time::MonoTime;

/// How long a sink paced by an interval waits on a source that shows nothing new before it
/// gets the last contents again (Zoom drops a stream that sends nothing for long; niri
/// #4587).
pub(crate) const IDLE_RESEND: Duration = Duration::from_millis(500);

/// One sink of a [`CaptureScheduler`]. Never used for two sinks of one scheduler.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct SinkId(u64);

/// How a sink takes its frames.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pacing {
    /// A frame per interval at most (a PipeWire stream's negotiated framerate).
    Interval(Duration),
    /// A frame when the sink asks ([`CaptureScheduler::ask`]): an image-copy session's
    /// frame, a one-shot screenshot.
    Asked,
}

/// Why a sink is due.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Due {
    /// It takes a frame if its source changed since its last frame.
    Changed,
    /// It takes a frame whatever changed: its first, or an idle resend.
    Always,
}

/// The sinks of the capture sources keyed by `K`, and their deadlines.
#[derive(Debug)]
pub(crate) struct CaptureScheduler<K> {
    sinks: Vec<Sink<K>>,
    next_id: u64,
    /// How many sinks were looked at for the due ones (a test's count of the work).
    #[cfg(test)]
    visits: std::cell::Cell<u64>,
}

#[derive(Debug)]
struct Sink<K> {
    id: SinkId,
    key: K,
    pacing: Pacing,
    /// An [`Pacing::Asked`] sink asked for a frame it did not get yet.
    asked: bool,
    /// The deadline of an [`Pacing::Interval`] sink's next frame.
    deadline: MonoTime,
    /// When the sink last took a frame; `None` before its first.
    last: Option<MonoTime>,
    /// Its source changed since its last frame (a paced sink's).
    changed: bool,
    /// Its next frame is due at its deadline whatever its source shows.
    repeats: bool,
    /// It missed a frame: when it tries again, unless a target is freed first.
    retry: Option<MonoTime>,
    missed: u64,
    late: u64,
}

impl<K: Copy + Eq> CaptureScheduler<K> {
    /// A scheduler without sinks.
    pub(crate) fn new() -> Self {
        Self {
            sinks: Vec::new(),
            next_id: 0,
            #[cfg(test)]
            visits: std::cell::Cell::new(0),
        }
    }

    /// Adds a sink of the source `key`, paced by `pacing`, at `now`.
    pub(crate) fn add(&mut self, key: K, pacing: Pacing, now: MonoTime) -> SinkId {
        let id = SinkId(self.next_id);
        self.next_id += 1;
        self.sinks.push(Sink {
            id,
            key,
            pacing,
            asked: false,
            deadline: now,
            last: None,
            changed: false,
            repeats: false,
            retry: None,
            missed: 0,
            late: 0,
        });
        id
    }

    /// The sink `id` is one of the source `key` from `now` on: it takes its first frame of it
    /// at once, whatever changed there before.
    pub(crate) fn retarget(&mut self, id: SinkId, key: K, now: MonoTime) {
        if let Some(sink) = self.sink_mut(id) {
            sink.key = key;
        }
        self.restart(id, now);
    }

    /// What the sink `id` took until `now` may not have reached who it is for: it takes a frame
    /// at once, as its first.
    pub(crate) fn restart(&mut self, id: SinkId, now: MonoTime) {
        if let Some(sink) = self.sink_mut(id) {
            sink.deadline = now;
            sink.last = None;
            sink.changed = false;
            sink.retry = None;
        }
    }

    /// Paces the sink `id` by `pacing` from now on: a paced sink's next deadline is an
    /// interval after its last frame.
    pub(crate) fn set_pacing(&mut self, id: SinkId, pacing: Pacing) {
        if let Some(sink) = self.sink_mut(id) {
            sink.pacing = pacing;
            if let (Pacing::Interval(interval), Some(last)) = (pacing, sink.last) {
                sink.deadline = add(last, interval);
            }
        }
    }

    /// The paced sink `id` takes one more frame at its next deadline, though its source shows
    /// nothing new.
    pub(crate) fn repeat(&mut self, id: SinkId) {
        if let Some(sink) = self.sink_mut(id) {
            sink.repeats = true;
        }
    }

    /// The source `key` shows something new (a frame of it was submitted): its paced sinks
    /// take a frame at their deadlines.
    pub(crate) fn source_changed(&mut self, key: K) {
        for sink in self.sinks.iter_mut().filter(|s| s.key == key) {
            sink.changed = true;
        }
    }

    /// The sink `id` was due on a change but its drawer found nothing new: it waits for
    /// the next change.
    pub(crate) fn unchanged(&mut self, id: SinkId) {
        if let Some(sink) = self.sink_mut(id) {
            sink.changed = false;
        }
    }

    /// A target of the sink `id` was freed: a sink that missed a frame is due again.
    pub(crate) fn freed(&mut self, id: SinkId) {
        if let Some(sink) = self.sink_mut(id) {
            sink.retry = None;
        }
    }

    /// Removes the sink `id` (gone already: nothing).
    pub(crate) fn remove(&mut self, id: SinkId) {
        self.sinks.retain(|s| s.id != id);
    }

    /// The sink `id` asks for a frame ([`Pacing::Asked`]; another sink: nothing).
    pub(crate) fn ask(&mut self, id: SinkId) {
        if let Some(sink) = self.sink_mut(id)
            && sink.pacing == Pacing::Asked
        {
            sink.asked = true;
        }
    }

    /// The sinks of `key` that are due at `now`, in the order they were added.
    pub(crate) fn due(&self, key: K, now: MonoTime) -> Vec<(SinkId, Due)> {
        #[cfg(test)]
        self.visited();
        self.sinks
            .iter()
            .filter(|s| s.key == key)
            .filter_map(|s| s.due(now).map(|due| (s.id, due)))
            .collect()
    }

    /// The sinks of every key that are due at `now`, by id: one look at each sink, for a
    /// pass over many sinks.
    pub(crate) fn due_by_id(&self, now: MonoTime) -> HashMap<SinkId, Due> {
        #[cfg(test)]
        self.visited();
        self.sinks
            .iter()
            .filter_map(|s| s.due(now).map(|due| (s.id, due)))
            .collect()
    }

    /// The sink `id` took a frame drawn at `now`: an asked sink waits to be asked again, a
    /// paced sink's deadline steps by its interval (from `now` if it was an interval late,
    /// counted in `late`).
    pub(crate) fn taken(&mut self, id: SinkId, now: MonoTime) {
        let Some(sink) = self.sink_mut(id) else {
            return;
        };
        sink.last = Some(now);
        sink.changed = false;
        sink.repeats = false;
        sink.retry = None;
        match sink.pacing {
            Pacing::Asked => sink.asked = false,
            Pacing::Interval(interval) => {
                let next = add(sink.deadline, interval);
                if next <= now {
                    sink.late += 1;
                    sink.deadline = add(now, interval);
                } else {
                    sink.deadline = next;
                }
            }
        }
    }

    /// The sink `id` was due at `now` but found no target free (counted in `missed`, once
    /// until it takes a frame): it tries again an interval later, or once a target is freed
    /// ([`Self::freed`]).
    pub(crate) fn missed(&mut self, id: SinkId, now: MonoTime) {
        if let Some(sink) = self.sink_mut(id) {
            if sink.retry.is_none() {
                sink.missed += 1;
            }
            let wait = match sink.pacing {
                Pacing::Interval(interval) => interval,
                Pacing::Asked => IDLE_RESEND,
            };
            sink.retry = Some(add(now, wait));
        }
    }

    /// The earliest time a paced sink becomes due: its first frame, its deadline once its
    /// source changed, or an idle resend (asked sinks are due as soon as they ask; a sink
    /// that waits for a target has none). The sinks that are `held` (nothing of their source
    /// can be drawn for them now) do not count. `None` without such a sink.
    pub(crate) fn next_deadline(&self, held: impl Fn(SinkId, K) -> bool) -> Option<MonoTime> {
        (self.sinks.iter())
            .filter(|sink| !held(sink.id, sink.key))
            .filter_map(Sink::next_deadline)
            .min()
    }

    /// How many frames the sink `id` missed and how many came late: `(missed, late)`.
    pub(crate) fn counts(&self, id: SinkId) -> Option<(u64, u64)> {
        self.sinks
            .iter()
            .find(|s| s.id == id)
            .map(|s| (s.missed, s.late))
    }

    /// Counts a look at every sink for the due ones.
    #[cfg(test)]
    fn visited(&self) {
        let sinks = u64::try_from(self.sinks.len()).unwrap_or(u64::MAX);
        self.visits.set(self.visits.get().saturating_add(sinks));
    }

    /// How many sinks were looked at for the due ones since the last call.
    #[cfg(test)]
    pub(crate) fn take_visits(&self) -> u64 {
        self.visits.take()
    }

    fn sink_mut(&mut self, id: SinkId) -> Option<&mut Sink<K>> {
        self.sinks.iter_mut().find(|s| s.id == id)
    }
}

impl<K> Sink<K> {
    fn due(&self, now: MonoTime) -> Option<Due> {
        if self.retry.is_some_and(|retry| now < retry) {
            return None;
        }
        let first = self.last.is_none();
        match self.pacing {
            Pacing::Asked => self
                .asked
                .then_some(if first { Due::Always } else { Due::Changed }),
            Pacing::Interval(interval) => {
                let idle = self.last.is_some_and(|last| add(last, IDLE_RESEND) <= now);
                // A frame a quarter interval early is on time (the source's frames come at its
                // refresh, give or take its jitter).
                let on_time = self.deadline <= add(now, interval / 4);
                if first || idle || (self.repeats && on_time) {
                    Some(Due::Always)
                } else {
                    (self.changed && on_time).then_some(Due::Changed)
                }
            }
        }
    }

    fn next_deadline(&self) -> Option<MonoTime> {
        if let Some(retry) = self.retry {
            return Some(retry);
        }
        match self.pacing {
            Pacing::Asked => None,
            Pacing::Interval(_) => match self.last {
                None => Some(self.deadline),
                Some(last) if self.changed || self.repeats => {
                    Some(self.deadline.min(add(last, IDLE_RESEND)))
                }
                Some(last) => Some(add(last, IDLE_RESEND)),
            },
        }
    }
}

/// `t + d`, saturating at the end of time.
fn add(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).unwrap_or(t)
}

#[cfg(test)]
mod tests {
    use koke_time::{Clock, ManualClock};

    use super::*;

    const KEY: u8 = 1;
    const OTHER: u8 = 2;
    /// 60 fps.
    const FRAME: Duration = Duration::from_nanos(16_666_667);

    fn clock() -> ManualClock {
        ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(10)))
    }

    #[test]
    fn an_asked_sink_takes_its_first_frame_at_once_and_later_ones_on_a_change() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Asked, clock.now());
        assert_eq!(s.due(KEY, clock.now()), [], "nothing asked yet");
        s.ask(id);
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Always)]);
        assert_eq!(s.due(OTHER, clock.now()), [], "another source");
        s.taken(id, clock.now());
        assert_eq!(s.due(KEY, clock.now()), [], "taken");
        clock.advance(Duration::from_secs(5));
        assert_eq!(s.due(KEY, clock.now()), [], "it waits, however long");
        s.ask(id);
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Changed)]);
        assert_eq!(
            s.next_deadline(|_, _| false),
            None,
            "an asked sink has no deadline"
        );
    }

    #[test]
    fn a_held_source_wakes_nothing_until_it_is_let_go() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let start = clock.now();
        let held = s.add(KEY, Pacing::Interval(FRAME), start);
        let other = s.add(OTHER, Pacing::Interval(FRAME), start);
        s.taken(other, start);
        assert_eq!(
            s.next_deadline(|_, _| false),
            Some(start),
            "the first frame"
        );
        assert_eq!(
            s.next_deadline(|_, key| key == KEY),
            Some(add(start, IDLE_RESEND)),
            "the other source's"
        );
        assert_eq!(s.next_deadline(|_, _| true), None);
        clock.advance(Duration::from_secs(1));
        assert_eq!(s.next_deadline(|_, _| false), Some(start), "due still");
        assert_eq!(s.due(KEY, clock.now()), [(held, Due::Always)]);
        assert_eq!(s.counts(held), Some((0, 0)), "nothing was missed");
    }

    /// G1c-rt-a-1: the due sinks by id are those `due` tells of each key, found in one look
    /// at each sink.
    #[test]
    fn the_due_sinks_by_id_are_those_of_every_key_in_one_look() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let asked = s.add(KEY, Pacing::Asked, clock.now());
        let waiting = s.add(KEY, Pacing::Asked, clock.now());
        let paced = s.add(OTHER, Pacing::Interval(FRAME), clock.now());
        s.ask(asked);
        let by_key: HashMap<SinkId, Due> = (s.due(KEY, clock.now()).into_iter())
            .chain(s.due(OTHER, clock.now()))
            .collect();
        s.take_visits();

        let due = s.due_by_id(clock.now());

        assert_eq!(due, by_key);
        assert_eq!(
            due,
            HashMap::from([(asked, Due::Always), (paced, Due::Always)])
        );
        assert!(!due.contains_key(&waiting), "it asked for nothing");
        assert_eq!(s.take_visits(), 3);
    }

    #[test]
    fn a_paced_sink_steps_its_deadline_by_the_interval_while_it_keeps_up() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        assert_eq!(
            s.due(KEY, clock.now()),
            [(id, Due::Always)],
            "the first at once"
        );
        let start = clock.now();
        s.taken(id, start);
        assert_eq!(
            s.next_deadline(|_, _| false),
            Some(add(start, IDLE_RESEND)),
            "nothing new yet"
        );
        s.source_changed(KEY);
        assert_eq!(s.next_deadline(|_, _| false), Some(add(start, FRAME)));
        // A 144 Hz output's frames: 7 ms apart, each a change, taken at the first one past
        // each deadline.
        let mut taken = Vec::new();
        for _ in 0..100 {
            clock.advance(Duration::from_millis(7));
            s.source_changed(KEY);
            if s.due(KEY, clock.now()) == [(id, Due::Changed)] {
                s.taken(id, clock.now());
                taken.push(clock.now());
            }
        }
        // 700 ms at 60 fps.
        assert_eq!(taken.len(), 42, "{taken:?}");
        let gaps: Vec<_> = taken
            .windows(2)
            .map(|w| w[1].saturating_duration_since(w[0]))
            .collect();
        assert!(
            gaps.iter()
                .all(|g| *g == Duration::from_millis(14) || *g == Duration::from_millis(21)),
            "two or three refreshes apart: {gaps:?}"
        );
        assert_eq!(s.counts(id), Some((0, 0)));
    }

    /// A 60 Hz output's frames for a 60 fps sink: they come at its deadlines give or take
    /// a little (the vblank's jitter, when the frame is planned): one a little early is on
    /// time, so that the sink takes every frame, not every other one.
    #[test]
    fn a_frame_a_little_early_is_on_time() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        s.taken(id, clock.now());
        let mut taken = 0;
        for i in 0..60 {
            // Alternately 1 ms early and 1 ms late around each refresh.
            let early = i % 2 == 0;
            clock.advance(if early {
                FRAME - Duration::from_millis(1)
            } else {
                FRAME + Duration::from_millis(1)
            });
            s.source_changed(KEY);
            if s.due(KEY, clock.now()) == [(id, Due::Changed)] {
                s.taken(id, clock.now());
                taken += 1;
            }
        }
        assert_eq!(taken, 60, "every frame");
        assert_eq!(s.counts(id), Some((0, 0)));
    }

    #[test]
    fn a_frame_an_interval_late_starts_the_deadlines_again_from_it() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        s.taken(id, clock.now());
        clock.advance(FRAME * 3);
        s.source_changed(KEY);
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Changed)]);
        s.taken(id, clock.now());
        assert_eq!(s.counts(id), Some((0, 1)), "late");
        s.source_changed(KEY);
        assert_eq!(s.next_deadline(|_, _| false), Some(add(clock.now(), FRAME)));
        assert_eq!(s.due(KEY, clock.now()), [], "not due again at once");
    }

    #[test]
    fn an_idle_paced_sink_gets_its_contents_again_every_half_second() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        s.taken(id, clock.now());
        let taken = clock.now();
        clock.advance(FRAME * 2);
        // The source showed nothing new: not due, and the next deadline is the resend's.
        assert_eq!(s.due(KEY, clock.now()), []);
        assert_eq!(s.next_deadline(|_, _| false), Some(add(taken, IDLE_RESEND)));
        clock.advance(IDLE_RESEND);
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Always)], "the resend");
        s.taken(id, clock.now());
        s.source_changed(KEY);
        assert_eq!(
            s.next_deadline(|_, _| false),
            Some(add(clock.now(), FRAME)),
            "a resend restarts the deadlines (it came late)"
        );
    }

    /// A frame that found no target free is counted once; the sink tries again an
    /// interval later (its drawer asks the consumer for its targets meanwhile), or as soon
    /// as a target is freed.
    #[test]
    fn a_missed_frame_is_counted_and_tried_again_an_interval_later() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Always)]);
        s.missed(id, clock.now());
        assert_eq!(s.counts(id), Some((1, 0)));
        assert_eq!(s.due(KEY, clock.now()), []);
        assert_eq!(s.next_deadline(|_, _| false), Some(add(clock.now(), FRAME)));
        clock.advance(FRAME);
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Always)], "tried again");
        s.missed(id, clock.now());
        assert_eq!(s.counts(id), Some((1, 0)), "the same missed frame");
        s.freed(id);
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Always)]);
        s.taken(id, clock.now());
        s.source_changed(KEY);
        clock.advance(FRAME);
        s.missed(id, clock.now());
        assert_eq!(s.counts(id).map(|(missed, _)| missed), Some(2), "another");
    }

    /// A paced sink is due on a change only when its source changed since its frame (a
    /// frame of its output was submitted): a deadline that passes without one sets no timer
    /// but the resend's. A frame drawn that found nothing new (`unchanged`) waits for the
    /// next change.
    #[test]
    fn a_paced_sink_waits_for_its_sources_change() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        s.taken(id, clock.now());
        let taken = clock.now();
        assert_eq!(s.next_deadline(|_, _| false), Some(add(taken, IDLE_RESEND)));
        s.source_changed(OTHER);
        assert_eq!(
            s.next_deadline(|_, _| false),
            Some(add(taken, IDLE_RESEND)),
            "another source"
        );
        s.source_changed(KEY);
        assert_eq!(
            s.next_deadline(|_, _| false),
            Some(add(taken, FRAME)),
            "the deadline"
        );
        assert_eq!(s.due(KEY, clock.now()), [], "not before it");
        clock.advance(FRAME);
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Changed)]);
        s.unchanged(id);
        assert_eq!(s.due(KEY, clock.now()), []);
        assert_eq!(s.next_deadline(|_, _| false), Some(add(taken, IDLE_RESEND)));
        // CP-M3-1b's E1-07: a deadline that found nothing new sets no timer in the past,
        // which would wake the loop again at once; the resend comes on time.
        assert!(
            s.next_deadline(|_, _| false) > Some(clock.now()),
            "no deadline in the past"
        );
        clock.advance(IDLE_RESEND - FRAME);
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Always)], "the resend");
    }

    /// A stream's consumer may take fewer frames than the source shows: its interval is
    /// set again once negotiated.
    #[test]
    fn a_paced_sinks_interval_can_be_set_again() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        s.taken(id, clock.now());
        let taken = clock.now();
        s.set_pacing(id, Pacing::Interval(FRAME * 2));
        s.source_changed(KEY);
        assert_eq!(s.next_deadline(|_, _| false), Some(add(taken, FRAME * 2)));
    }

    #[test]
    fn a_sink_that_repeats_takes_one_more_frame_at_its_deadline() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        s.taken(id, clock.now());
        assert_eq!(s.due(KEY, clock.now()), []);

        s.repeat(id);
        assert_eq!(s.due(KEY, clock.now()), [], "not before its deadline");
        let next = s.next_deadline(|_, _| false).expect("a deadline");
        assert_eq!(next, add(clock.now(), FRAME));
        clock.advance(FRAME);
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Always)]);
        s.taken(id, clock.now());
        clock.advance(FRAME);
        assert_eq!(s.due(KEY, clock.now()), [], "one");
        assert!(s.next_deadline(|_, _| false) > Some(add(clock.now(), FRAME)));
    }

    /// ADR-051: a sink turned to another source takes a frame of it at once, though it took
    /// one just now or waits for a target, and none of its former source's any more.
    #[test]
    fn a_retargeted_sink_starts_over_on_its_new_source() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let id = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        s.taken(id, clock.now());
        s.source_changed(KEY);
        s.retarget(id, OTHER, clock.now());
        assert_eq!(s.due(KEY, clock.now()), []);
        assert_eq!(s.due(OTHER, clock.now()), [(id, Due::Always)]);
        assert_eq!(s.next_deadline(|_, _| false), Some(clock.now()));

        s.missed(id, clock.now());
        assert_eq!(s.due(OTHER, clock.now()), []);
        s.retarget(id, KEY, clock.now());
        assert_eq!(s.due(KEY, clock.now()), [(id, Due::Always)]);
        s.taken(id, clock.now());
        assert_eq!(
            s.next_deadline(|_, _| false),
            Some(add(clock.now(), IDLE_RESEND))
        );
        s.source_changed(KEY);
        assert_eq!(
            s.next_deadline(|_, _| false),
            Some(add(clock.now(), FRAME)),
            "its pace"
        );
    }

    #[test]
    fn sinks_are_independent_and_removed_ones_are_gone() {
        let clock = clock();
        let mut s = CaptureScheduler::new();
        let a = s.add(KEY, Pacing::Asked, clock.now());
        let b = s.add(KEY, Pacing::Interval(FRAME), clock.now());
        let c = s.add(OTHER, Pacing::Interval(FRAME), clock.now());
        assert_ne!(a, b);
        s.ask(a);
        assert_eq!(
            s.due(KEY, clock.now()),
            [(a, Due::Always), (b, Due::Always)]
        );
        s.remove(a);
        s.ask(a);
        s.taken(a, clock.now());
        assert_eq!(s.due(KEY, clock.now()), [(b, Due::Always)]);
        assert_eq!(s.counts(a), None);
        s.remove(b);
        s.remove(c);
        assert_eq!(s.next_deadline(|_, _| false), None);
        let d = s.add(KEY, Pacing::Asked, clock.now());
        assert!(![a, b, c].contains(&d), "ids are never used again");
    }
}
