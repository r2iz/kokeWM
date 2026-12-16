// SPDX-License-Identifier: GPL-3.0-or-later
//! A loop's UI clock (m7-plan 4.11, C16-1): the main thread's CPU time from the start of a
//! loop's decoration work, which the loop's layouts, the installs of the layout worker's
//! results and the publication share.
//!
//! | Rule | |
//! |---|---|
//! | a share | each job starts its next unit only while the clock reads less than its share ([`UiClock::may_start`]); the rest waits for the next loop |
//! | a unit's estimate | a unit that is not the loop's first starts only if its estimated time, with the publication's that follows it, fits what is left of [`UI_SHARE`] less [`FIT_HEADROOM`] ([`UiClock::fits`]; J-5816 (a): `rates`, learned from the units the loops ran; J-6002); the unit waits for the next loop, where it may be the first |
//! | at least one | only the loop's first unit starts whatever the clock reads: a job after another starts none past its share |
//! | a unit that cannot wait | is charged all the same ([`UiClock::unit`] without asking): its time counts against the jobs after it |
//! | an exception | a loop where one unit alone took more than the whole share ([`UI_SHARE`]): [`Spent::overran`], counted by the app |
//!
//! The clock reads its CPU at its start and at the end of each unit: the work between two
//! units counts in the next unit's time. It reads it at each unit's start too, so that
//! [`Spent::parts`] tells a unit's own time from the work before it, and the rates learn from
//! the units' own.

use std::rc::Rc;
use std::time::Duration;

pub(crate) use self::rates::UnitRates;

/// What a loop's layouts, installs and publication take of the main thread together (m7-plan
/// 4.11: C16's share of the loop's 868 µs; inferred, measured after C16).
pub(crate) const UI_SHARE: Duration = Duration::from_micros(500);

/// What a unit that is not the loop's first leaves of [`UI_SHARE`] for its estimate's error and
/// the noise of a quiet machine (J-6002): the estimates (a decaying maximum a kind) fell short
/// of a loop's later layout and its publication by up to about 90 µs at a quiet time (eight
/// windows of the loop tree, two laid out in a loop estimated to end within 400 µs, ended at
/// 489 µs; with 50 µs, at 497 µs).
pub(crate) const FIT_HEADROOM: Duration = Duration::from_micros(150);

/// The main thread's CPU time (the loop's thread: `CLOCK_THREAD_CPUTIME_ID`; a fake in
/// tests).
pub(crate) trait CpuTime {
    /// The CPU time the thread has taken, increasing.
    fn taken(&self) -> Duration;

    /// The reading at a unit's start, which only splits the unit's time from the work before
    /// it ([`Parts`]): [`Self::taken`] (a fake CPU whose readings each take a tick reads it
    /// as the last reading, so that each unit costs a tick).
    fn at_unit_start(&self) -> Duration {
        self.taken()
    }
}

/// The calling thread's CPU time.
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct ThreadCpu;

impl CpuTime for ThreadCpu {
    fn taken(&self) -> Duration {
        let t = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
        Duration::new(
            u64::try_from(t.tv_sec).unwrap_or(0),
            u32::try_from(t.tv_nsec).unwrap_or(0),
        )
    }
}

/// What a unit of a loop's UI work is: each kind's time a unit of size is learned apart
/// ([`UnitRates`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum UnitKind {
    /// An install of a layout worker's result (its size: the present nodes).
    Install,
    /// A window laid out again (its size: the `koke_ui::presence` cost of what it lays out in
    /// the loop; none if it only asks the worker).
    Layout,
    /// The loop's publication (its size: what it applies on the main loop,
    /// `playback::publication_work`: the prepared publications' work, the nodes of those worked
    /// out there; J-5918 (i)).
    Publication,
}

/// One loop's UI clock (the table of [`self`](crate::app::ui::ui_clock)).
pub(crate) struct UiClock {
    cpu: Rc<dyn CpuTime>,
    rates: UnitRates,
    started: Duration,
    read: Duration,
    units: usize,
    counts: UnitCounts,
    longest: Duration,
    parts: Parts,
    deferred: usize,
}

/// What a loop's UI time went to: each kind's units' own time, and the work before each unit
/// (charged to it: the clock's time between its start or a unit's end and the next unit's
/// start).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Parts {
    /// The installs' own time.
    pub(crate) install: Duration,
    /// The layouts' own time.
    pub(crate) layout: Duration,
    /// The publication's own time.
    pub(crate) publication: Duration,
    /// The work before the units.
    pub(crate) between: Duration,
}

/// How many units of each kind a loop ran.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UnitCounts {
    /// Installs of the layout worker's results.
    pub(crate) install: usize,
    /// Windows laid out again.
    pub(crate) layout: usize,
    /// Publications.
    pub(crate) publication: usize,
}

/// What a loop's UI work took.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Spent {
    /// The CPU time from the clock's start to its last unit's end.
    pub(crate) used: Duration,
    /// The units that ran.
    pub(crate) units: usize,
    /// Those of each kind.
    pub(crate) counts: UnitCounts,
    /// The longest unit, if it alone took more than [`UI_SHARE`] (the loop is an exception).
    pub(crate) overran: Option<Duration>,
    /// What the time went to.
    pub(crate) parts: Parts,
    /// The units that waited for the next loop for their estimate ([`UiClock::fits`]).
    pub(crate) deferred: usize,
}

impl UiClock {
    /// A loop's clock, from `cpu`'s reading now, its units estimated on the seeds.
    #[cfg(test)]
    pub(crate) fn start(cpu: Rc<dyn CpuTime>) -> Self {
        Self::with_rates(cpu, UnitRates::default())
    }

    /// A loop's clock, from `cpu`'s reading now, its units estimated by `rates` (those the
    /// loops before learned: [`Self::rates`]).
    pub(crate) fn with_rates(cpu: Rc<dyn CpuTime>, rates: UnitRates) -> Self {
        let started = cpu.taken();
        Self {
            cpu,
            rates,
            started,
            read: started,
            units: 0,
            counts: UnitCounts::default(),
            longest: Duration::ZERO,
            parts: Parts::default(),
            deferred: 0,
        }
    }

    /// The rates, with what this loop's units taught them.
    pub(crate) fn rates(&self) -> UnitRates {
        self.rates
    }

    /// The CPU time the loop's UI work took so far (to its last unit's end).
    pub(crate) fn used(&self) -> Duration {
        self.read.saturating_sub(self.started)
    }

    /// Whether a job whose share is `share` (at most [`UI_SHARE`]) may start its next unit:
    /// no unit ran yet in this loop, or the clock reads less than the share.
    pub(crate) fn may_start(&self, share: Duration) -> bool {
        self.units == 0 || self.used() < share.min(UI_SHARE)
    }

    /// Whether a job whose share is `share` may start a unit of `kind` and `size`, the loop's
    /// publication of a size of `publication` after it (J-5816 (a); J-5918 (i): what the
    /// publication applies, [`UnitKind::Publication`]): the loop's first unit always; another
    /// while the clock reads less than the share ([`Self::may_start`]) and the unit's estimated
    /// time, with the publication's, fits what is left of [`UI_SHARE`] less [`FIT_HEADROOM`]. A
    /// unit refused for its estimate is counted ([`Spent::deferred`]): it waits for the next
    /// loop.
    pub(crate) fn fits(
        &mut self,
        share: Duration,
        kind: UnitKind,
        size: usize,
        publication: usize,
    ) -> bool {
        if self.units == 0 {
            return true;
        }
        if !self.may_start(share) {
            return false;
        }
        let estimate = self.rates.estimate(kind, size)
            + self.rates.estimate(UnitKind::Publication, publication);
        let fits = self.used() + estimate + FIT_HEADROOM <= UI_SHARE;
        if !fits {
            self.deferred += 1;
        }
        fits
    }

    /// Runs `unit`, of `kind` and `size`, as one of the loop's units, its time charged to the
    /// clock and taught to the rates.
    pub(crate) fn unit<T>(&mut self, kind: UnitKind, size: usize, unit: impl FnOnce() -> T) -> T {
        let begun = self.cpu.at_unit_start().max(self.read);
        let done = unit();
        let read = self.cpu.taken().max(begun);
        self.longest = self.longest.max(read - self.read);
        let own = read - begun;
        self.parts.between += begun - self.read;
        let (part, count) = match kind {
            UnitKind::Install => (&mut self.parts.install, &mut self.counts.install),
            UnitKind::Layout => (&mut self.parts.layout, &mut self.counts.layout),
            UnitKind::Publication => (&mut self.parts.publication, &mut self.counts.publication),
        };
        *part += own;
        *count += 1;
        self.rates.learn(kind, size, own);
        self.read = read;
        self.units += 1;
        done
    }

    /// What the loop's UI work took.
    pub(crate) fn finish(self) -> Spent {
        Spent {
            used: self.used(),
            units: self.units,
            counts: self.counts,
            overran: (self.longest > UI_SHARE).then_some(self.longest),
            parts: self.parts,
            deferred: self.deferred,
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! CPU clocks for tests.

    use std::cell::Cell;
    use std::time::Duration;

    use super::CpuTime;

    /// A CPU that a test moves on ([`Self::advance`]).
    #[derive(Debug, Default)]
    pub(crate) struct ManualCpu(Cell<Duration>);

    impl ManualCpu {
        /// It took `by` more.
        pub(crate) fn advance(&self, by: Duration) {
            self.0.set(self.0.get() + by);
        }
    }

    impl CpuTime for ManualCpu {
        fn taken(&self) -> Duration {
            self.0.get()
        }
    }

    /// A CPU each of whose readings is a tick after the one before (a unit's start reads the
    /// last reading): every unit of a [`UiClock`](super::UiClock) costs a tick.
    #[derive(Debug, Default)]
    pub(crate) struct TickingCpu {
        tick: Duration,
        next: Cell<Duration>,
        last: Cell<Duration>,
    }

    impl TickingCpu {
        /// Each reading `tick` after the one before.
        pub(crate) fn new(tick: Duration) -> Self {
            Self {
                tick,
                next: Cell::new(Duration::ZERO),
                last: Cell::new(Duration::ZERO),
            }
        }
    }

    impl CpuTime for TickingCpu {
        fn taken(&self) -> Duration {
            let taken = self.next.get();
            self.next.set(taken + self.tick);
            self.last.set(taken);
            taken
        }

        fn at_unit_start(&self) -> Duration {
            self.last.get()
        }
    }
}

pub(crate) mod rates;

#[cfg(test)]
mod tests;
