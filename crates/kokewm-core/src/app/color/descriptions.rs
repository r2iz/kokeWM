// SPDX-License-Identifier: GPL-3.0-or-later
//! The ledger of image descriptions (m5b-plan 4.3; ADR-029 decision 15; m5b-tables 1.5) and
//! the clients' budgets of color objects.
//!
//! A record holds one checked description. It lives while something refers to it (a
//! client's ready description object, a surface's pending or applied state, an output's
//! description) and goes with the last of them. Equal descriptions (koke-color's
//! normalized key) share the record while it lives; after, an equal one is a new record.
//! Each record has two identities: a 64-bit one, from 1 up, never used again; and, given it
//! the first time a version-1 client is told of it, a 32-bit one, not 0 and unique among
//! the live records, that goes back with the record (the smallest free one is taken again
//! once the numbers have gone round). The ledger holds at most [`Limits::records`]
//! records.
//!
//! Each client may hold [`Limits::objects`] description objects and [`Limits::creators`]
//! unfinished creators: an object reserves its place as it is made and gives it back as it
//! goes. A creator goes with its `create` (its destructor; the interface has no destroy) or,
//! unfinished, with its client. A client is warned once for its connection as its unfinished
//! creators reach [`CREATORS_WARNED`] ([`Budgets::many_creators`]; judgment-log 145, the
//! user's Q3: not again once its budget went and came back); the creators a client leaves
//! unfinished as it goes are told at DEBUG by what they had set (judgment-log 137). Both
//! lines name the client's process by the pid its socket had as its budget was made.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use koke_color::{DescriptionKey, ImageDescription, ParametricParams};
use koke_resource::census::{Census, Tracked};
use smithay::reexports::wayland_server::backend::ClientId;

use crate::app::census_keys::{
    COLOR_CREATORS, COLOR_IMAGE_DESCRIPTION_OBJECTS, COLOR_IMAGE_DESCRIPTIONS,
};
use crate::protocols::color_management::{DescriptionRecord, LedgerFull, Reservation, Spend};

/// How much the ledger and each client may hold (ADR-029 decision 15; the numbers are an
/// inference that CP-M5b-2 reviews; the creators' was raised from 64 when Firefox 160 left
/// creators unfinished: judgment-log 137, J-10282).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    /// The records of the whole ledger.
    pub(crate) records: usize,
    /// A client's image description objects, ready or failed.
    pub(crate) objects: usize,
    /// A client's creators that have not made their description.
    pub(crate) creators: usize,
}

impl Limits {
    /// The budgets of ADR-029 decision 15.
    pub(crate) const DEFAULT: Limits = Limits {
        records: 65536,
        objects: 4096,
        creators: 4096,
    };
}

/// A client's unfinished creators at which it is warned, once (J-10283): a creator is short
/// lived, so a client holding this many is likely dropping them on its side.
pub(crate) const CREATORS_WARNED: usize = 64;

/// A reference to a record of the ledger: clones refer to the same record, which lives
/// while one of them does.
#[derive(Clone, Debug)]
pub(crate) struct DescriptionRef(Arc<Record>);

impl DescriptionRef {
    /// The record's 64-bit identity.
    pub(crate) fn wide_identity(&self) -> u64 {
        self.0.wide
    }
}

impl DescriptionRecord for DescriptionRef {
    fn description(&self) -> &ImageDescription {
        &self.0.description
    }

    fn wide_identity(&self) -> u64 {
        self.0.wide
    }
}

/// A record: its description, key and identities; going, it tells the ledger.
#[derive(Debug)]
struct Record {
    description: ImageDescription,
    key: DescriptionKey,
    wide: u64,
    narrow: Mutex<Option<u32>>,
    gone: Arc<Mutex<Vec<Gone>>>,
    _tracked: Tracked,
}

/// What a record that went leaves the ledger to do.
#[derive(Debug)]
struct Gone {
    key: DescriptionKey,
    narrow: Option<u32>,
}

impl Drop for Record {
    fn drop(&mut self) {
        let narrow = *self
            .narrow
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        self.gone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Gone {
                key: self.key.clone(),
                narrow,
            });
    }
}

/// The 32-bit identities of the live records: not 0, unique among them. New ones count up
/// from 1; once they have reached the largest, the smallest free one is taken.
#[derive(Debug)]
struct NarrowIdentities {
    largest: u32,
    /// The next never-used one, until they have gone round.
    fresh: Option<u32>,
    live: BTreeSet<u32>,
}

impl NarrowIdentities {
    /// Identities from 1 to `largest`.
    fn new(largest: u32) -> Self {
        Self {
            largest,
            fresh: (largest >= 1).then_some(1),
            live: BTreeSet::new(),
        }
    }

    /// A free identity, now live; `None` if every one is.
    fn take(&mut self) -> Option<u32> {
        let id = match self.fresh {
            Some(id) => {
                self.fresh = id.checked_add(1).filter(|&next| next <= self.largest);
                id
            }
            None => self.smallest_free()?,
        };
        self.live.insert(id);
        Some(id)
    }

    fn smallest_free(&self) -> Option<u32> {
        let mut candidate = 1;
        for &id in &self.live {
            if id != candidate {
                break;
            }
            candidate = id.checked_add(1)?;
        }
        (candidate <= self.largest).then_some(candidate)
    }

    /// `id` is free again.
    fn give_back(&mut self, id: u32) {
        self.live.remove(&id);
    }
}

/// The ledger of image descriptions.
#[derive(Debug)]
pub(crate) struct Descriptions {
    census: Census,
    records: HashMap<DescriptionKey, Weak<Record>>,
    gone: Arc<Mutex<Vec<Gone>>>,
    /// The next 64-bit identity.
    next_wide: u64,
    narrow: NarrowIdentities,
    limit: usize,
    /// The descriptions refused for a full ledger.
    rejected: u64,
}

impl Descriptions {
    /// An empty ledger of at most `limit` records, counted in `census`.
    pub(crate) fn new(census: &Census, limit: usize) -> Self {
        Self::with_narrow(census, limit, u32::MAX)
    }

    /// As [`Descriptions::new`], with the 32-bit identities up to `largest` only (the tests
    /// go round with fewer).
    ///
    /// # Panics
    ///
    /// If `limit` records would not each have one.
    fn with_narrow(census: &Census, limit: usize, largest: u32) -> Self {
        assert!(
            usize::try_from(largest).is_ok_and(|largest| limit <= largest),
            "each live record has a 32-bit identity"
        );
        Self {
            census: census.clone(),
            records: HashMap::new(),
            gone: Arc::default(),
            next_wide: 1,
            narrow: NarrowIdentities::new(largest),
            limit,
            rejected: 0,
        }
    }

    /// The record of `description`: the live record of an equal one, or a new one; fails
    /// with [`LedgerFull`] when a new one does not fit.
    pub(crate) fn insert(
        &mut self,
        description: ImageDescription,
    ) -> Result<DescriptionRef, LedgerFull> {
        self.collect();
        let key = description.key();
        if let Some(record) = self.records.get(&key).and_then(Weak::upgrade) {
            return Ok(DescriptionRef(record));
        }
        if self.records.len() >= self.limit {
            self.rejected += 1;
            return Err(LedgerFull);
        }
        Ok(self.add(key, description))
    }

    /// The record of `description` for the compositor's own use (an output's description):
    /// as [`Descriptions::insert`], but a new record is made even when the clients' records
    /// fill the ledger. The outputs are few, and a full ledger must not keep an output
    /// advertising what it no longer shows.
    pub(crate) fn insert_own(&mut self, description: ImageDescription) -> DescriptionRef {
        self.collect();
        let key = description.key();
        if let Some(record) = self.records.get(&key).and_then(Weak::upgrade) {
            return DescriptionRef(record);
        }
        self.add(key, description)
    }

    /// A new record of `description`, whose key is `key`.
    fn add(&mut self, key: DescriptionKey, description: ImageDescription) -> DescriptionRef {
        let wide = self.next_wide;
        self.next_wide += 1;
        let record = Arc::new(Record {
            description,
            key: key.clone(),
            wide,
            narrow: Mutex::new(None),
            gone: Arc::clone(&self.gone),
            _tracked: self.census.track(COLOR_IMAGE_DESCRIPTIONS),
        });
        self.records.insert(key, Arc::downgrade(&record));
        DescriptionRef(record)
    }

    /// The 32-bit identity of `record`, given it now if it has none.
    pub(crate) fn narrow_identity(&mut self, record: &DescriptionRef) -> u32 {
        let mut narrow = record
            .0
            .narrow
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(id) = *narrow {
            return id;
        }
        self.collect();
        let id = self
            .narrow
            .take()
            .expect("the live records are fewer than the 32-bit identities");
        *narrow = Some(id);
        id
    }

    /// The records alive now.
    pub(crate) fn live(&mut self) -> usize {
        self.collect();
        self.records.len()
    }

    /// How many descriptions a full ledger refused.
    pub(crate) fn rejected(&self) -> u64 {
        self.rejected
    }

    /// Forgets the records that went, giving their 32-bit identities back. A key whose
    /// record went may have a new record already: that one stays.
    fn collect(&mut self) {
        let gone = std::mem::take(&mut *self.gone.lock().unwrap_or_else(PoisonError::into_inner));
        for Gone { key, narrow } in gone {
            if self
                .records
                .get(&key)
                .is_some_and(|record| record.strong_count() == 0)
            {
                self.records.remove(&key);
            }
            if let Some(id) = narrow {
                self.narrow.give_back(id);
            }
        }
    }
}

/// One client's spending, while it holds color objects.
#[derive(Debug)]
struct ClientBudget {
    client: ClientId,
    /// The pid of its process, as its socket had it when the budget was made.
    pid: Option<u32>,
    objects: AtomicUsize,
    creators: AtomicUsize,
    /// It was told once that the ledger is full.
    warned_full: AtomicBool,
    /// The creators it left unfinished as it went.
    left: Mutex<Unfinished>,
}

impl ClientBudget {
    fn new(client: ClientId, pid: Option<u32>) -> Self {
        Self {
            client,
            pid,
            objects: AtomicUsize::new(0),
            creators: AtomicUsize::new(0),
            warned_full: AtomicBool::new(false),
            left: Mutex::default(),
        }
    }

    fn counter(&self, spend: Spend) -> &AtomicUsize {
        match spend {
            Spend::Description => &self.objects,
            Spend::Creator => &self.creators,
        }
    }
}

/// The last of the client's color objects went. Unfinished creators go only with their
/// client, so if it left some, it went: they are told.
impl Drop for ClientBudget {
    fn drop(&mut self) {
        let left = self.left.get_mut().unwrap_or_else(PoisonError::into_inner);
        let creators = left.total();
        if creators > 0 {
            tracing::debug!(
                client = ?self.client,
                pid = %self.pid.map_or_else(|| "unknown".to_owned(), |pid| pid.to_string()),
                creators,
                nothing = left.nothing,
                tf_only = left.tf_only,
                primaries_only = left.primaries_only,
                both = left.both,
                with_luminances = left.with_luminances,
                "color: a client went with unfinished image description creators"
            );
        }
    }
}

/// Creators left unfinished, counted by what they had set.
#[derive(Debug, Default)]
struct Unfinished {
    nothing: u64,
    tf_only: u64,
    primaries_only: u64,
    /// The transfer function and the primaries, without luminances.
    both: u64,
    /// Luminances, whatever else.
    with_luminances: u64,
}

impl Unfinished {
    /// Counts a creator that had set `set`.
    fn count(&mut self, set: &ParametricParams) {
        let group = match (
            set.luminances.is_some(),
            set.tf.is_some(),
            set.primaries.is_some(),
        ) {
            (true, _, _) => &mut self.with_luminances,
            (false, false, false) => &mut self.nothing,
            (false, true, false) => &mut self.tf_only,
            (false, false, true) => &mut self.primaries_only,
            (false, true, true) => &mut self.both,
        };
        *group += 1;
    }

    fn total(&self) -> u64 {
        self.nothing + self.tf_only + self.primaries_only + self.both + self.with_luminances
    }
}

/// A client's many unfinished creators, to warn of ([`Budgets::many_creators`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ManyCreators {
    /// The unfinished creators it holds.
    pub(crate) held: usize,
    /// How many it may hold.
    pub(crate) budget: usize,
    /// The pid of its process ([`Budgets::reserve`]).
    pub(crate) pid: Option<u32>,
}

/// What a reservation holds: its client's budget, which it gives back, and its count.
struct Spent {
    budget: Arc<ClientBudget>,
    spend: Spend,
    _tracked: Tracked,
}

impl Drop for Spent {
    fn drop(&mut self) {
        self.budget
            .counter(self.spend)
            .fetch_sub(1, Ordering::Relaxed);
    }
}

/// The clients' budgets of color objects.
#[derive(Debug)]
pub(crate) struct Budgets {
    census: Census,
    clients: HashMap<ClientId, Weak<ClientBudget>>,
    objects: usize,
    creators: usize,
}

impl Budgets {
    /// Budgets of `objects` description objects and `creators` creators per client.
    pub(crate) fn new(census: &Census, objects: usize, creators: usize) -> Self {
        Self {
            census: census.clone(),
            clients: HashMap::new(),
            objects,
            creators,
        }
    }

    /// Reserves `spend` of `client`'s budget; `None` if it is spent. `pid` tells the pid of
    /// the client's process for the log lines; it is asked only as the budget is made (the
    /// client held no color objects), as it cannot be read once the client has gone.
    pub(crate) fn reserve(
        &mut self,
        client: &ClientId,
        spend: Spend,
        pid: impl FnOnce() -> Option<u32>,
    ) -> Option<Reservation> {
        let budget = self.budget(client, pid);
        let limit = match spend {
            Spend::Description => self.objects,
            Spend::Creator => self.creators,
        };
        let counter = budget.counter(spend);
        if counter.load(Ordering::Relaxed) >= limit {
            return None;
        }
        counter.fetch_add(1, Ordering::Relaxed);
        let key = match spend {
            Spend::Description => COLOR_IMAGE_DESCRIPTION_OBJECTS,
            Spend::Creator => COLOR_CREATORS,
        };
        Some(Reservation::new(Spent {
            budget,
            spend,
            _tracked: self.census.track(key),
        }))
    }

    /// Whether `client` is to be warned that the ledger is full: the first time only.
    pub(crate) fn first_full(&mut self, client: &ClientId) -> bool {
        !self
            .budget(client, || None)
            .warned_full
            .swap(true, Ordering::Relaxed)
    }

    /// `client`'s unfinished creators, if they are [`CREATORS_WARNED`] or more (a warning
    /// told once for its connection: `ClientWarning::ManyColorCreators`).
    pub(crate) fn many_creators(&mut self, client: &ClientId) -> Option<ManyCreators> {
        let budget = self.budget(client, || None);
        let held = budget.creators.load(Ordering::Relaxed);
        if held < CREATORS_WARNED {
            return None;
        }
        Some(ManyCreators {
            held,
            budget: self.creators,
            pid: budget.pid,
        })
    }

    /// A creator of `client` went without its `create`, having set `set`: counted for the
    /// DEBUG line of the client's going.
    pub(crate) fn left_unfinished(&mut self, client: &ClientId, set: &ParametricParams) {
        self.budget(client, || None)
            .left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .count(set);
    }

    /// `client`'s budget, made with the pid `pid` tells if it has none alive. The budgets of
    /// clients whose objects all went are forgotten on the way.
    fn budget(
        &mut self,
        client: &ClientId,
        pid: impl FnOnce() -> Option<u32>,
    ) -> Arc<ClientBudget> {
        if let Some(budget) = self.clients.get(client).and_then(Weak::upgrade) {
            return budget;
        }
        self.clients.retain(|_, budget| budget.strong_count() > 0);
        let budget = Arc::new(ClientBudget::new(client.clone(), pid()));
        self.clients.insert(client.clone(), Arc::downgrade(&budget));
        budget
    }
}

#[cfg(test)]
mod tests;
