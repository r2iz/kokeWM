// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m5b-plan Q2, m5b-tables 1.5): the ledger's two identities and its sharing. The 32-bit
//! identities go round with 8 bits here (m5b-plan 4.3): unique among the live records, the
//! smallest free one taken again once they have gone round; the 64-bit ones are never used
//! again; equal descriptions share a record only while it lives.

use std::collections::BTreeSet;

use koke_color::{
    ImageDescription, Luminances, NamedPrimaries, Nits, ParametricParams, PrimariesParam, Tf,
};
use koke_resource::census::Census;
use proptest::prelude::*;

use super::{DescriptionRef, Descriptions, NarrowIdentities};
use crate::app::census_keys::COLOR_IMAGE_DESCRIPTIONS;
use crate::protocols::color_management::LedgerFull;

/// An SDR description of reference white `n` cd/m²: different for each `n`.
fn description(n: u32) -> ImageDescription {
    let nits = |v: f64| Nits::new(v).expect("a luminance");
    let reference = 80.0 + f64::from(n);
    ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::Gamma22),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Srgb)),
        luminances: Some(Luminances::new(nits(0.2), nits(reference), nits(reference)).expect("ok")),
        ..ParametricParams::default()
    })
    .expect("a description")
}

#[test]
fn narrow_identities_count_up_then_take_the_smallest_free() {
    let mut ids = NarrowIdentities::new(255);
    let first: Vec<u32> = (0..255).map(|_| ids.take().expect("free")).collect();
    assert_eq!(first, (1..=255).collect::<Vec<_>>(), "from 1, not 0");
    assert_eq!(ids.take(), None, "all live");
    ids.give_back(200);
    ids.give_back(17);
    assert_eq!(ids.take(), Some(17));
    assert_eq!(ids.take(), Some(200));
    assert_eq!(ids.take(), None);
}

/// m5b-tables 1.5: with 8 bits, records come and go past 255 identities; the live ones
/// never share one, and none is 0.
#[test]
fn narrow_identities_go_round_without_collisions() {
    let census = Census::default();
    let mut ledger = Descriptions::with_narrow(&census, 255, 255);
    let mut live: Vec<DescriptionRef> = Vec::new();
    for n in 0..2000u32 {
        let record = ledger.insert(description(n)).expect("room");
        ledger.narrow_identity(&record);
        live.push(record);
        if live.len() > 200 {
            live.remove((n as usize * 7) % live.len());
        }
        let ids: BTreeSet<u32> = live.iter().map(|r| ledger.narrow_identity(r)).collect();
        assert_eq!(ids.len(), live.len(), "unique among the live at {n}");
        assert!(!ids.contains(&0));
    }
}

proptest! {
    /// m5b-tables 1.5: whatever the order records come and go in, the live records' 64-bit
    /// identities are unique and never one a gone record had, and their 32-bit ones are
    /// unique among them.
    #[test]
    fn identities_stay_unique_as_records_come_and_go(
        steps in proptest::collection::vec((0u32..12, any::<bool>(), any::<bool>()), 1..200),
    ) {
        let census = Census::default();
        let mut ledger = Descriptions::with_narrow(&census, 16, 16);
        let mut held: Vec<DescriptionRef> = Vec::new();
        let mut ever: BTreeSet<u64> = BTreeSet::new();
        let mut gone: BTreeSet<u64> = BTreeSet::new();
        for (n, keep, narrow) in steps {
            let record = ledger.insert(description(n)).expect("room");
            if narrow {
                ledger.narrow_identity(&record);
            }
            ever.insert(record.wide_identity());
            if keep {
                held.push(record);
            } else if !held.is_empty() {
                let dropped = held.remove(n as usize % held.len());
                if !held.iter().any(|r| r.wide_identity() == dropped.wide_identity()) {
                    gone.insert(dropped.wide_identity());
                }
            }
            let wide: BTreeSet<u64> = held.iter().map(DescriptionRef::wide_identity).collect();
            prop_assert!(wide.is_disjoint(&gone), "a gone record's identity came back");
            let mut by_record: Vec<(u64, u32)> = held
                .iter()
                .map(|r| (r.wide_identity(), ledger.narrow_identity(r)))
                .collect();
            by_record.sort_unstable();
            by_record.dedup();
            let narrow: BTreeSet<u32> = by_record.iter().map(|&(_, id)| id).collect();
            prop_assert_eq!(narrow.len(), by_record.len());
            prop_assert!(!narrow.contains(&0));
        }
        prop_assert!(!ever.contains(&0));
        drop(held);
        prop_assert_eq!(ledger.live(), 0);
        prop_assert_eq!(census.snapshot().count(COLOR_IMAGE_DESCRIPTIONS), 0);
    }
}

/// m5b-plan 4.3: equal descriptions share a record while it lives; after it went, an equal
/// one is a new record with a new 64-bit identity.
#[test]
fn equal_descriptions_share_a_record_only_while_it_lives() {
    let census = Census::default();
    let mut ledger = Descriptions::new(&census, 16);
    let a = ledger.insert(description(1)).expect("room");
    let b = ledger.insert(description(1)).expect("room");
    let other = ledger.insert(description(2)).expect("room");
    assert_eq!(a.wide_identity(), b.wide_identity());
    assert_ne!(a.wide_identity(), other.wide_identity());
    assert_eq!(census.snapshot().count(COLOR_IMAGE_DESCRIPTIONS), 2);
    let old = a.wide_identity();
    drop((a, b));
    assert_eq!(ledger.live(), 1);
    let again = ledger.insert(description(1)).expect("room");
    assert!(again.wide_identity() > old, "never used again");
}

/// The ledger's limit counts the live records; an equal description needs no room.
#[test]
fn a_full_ledger_refuses_new_records_only() {
    let census = Census::default();
    let mut ledger = Descriptions::new(&census, 2);
    let a = ledger.insert(description(1)).expect("room");
    let _b = ledger.insert(description(2)).expect("room");
    assert_eq!(ledger.insert(description(3)).map(|_| ()), Err(LedgerFull));
    assert_eq!(ledger.rejected(), 1);
    assert!(ledger.insert(description(1)).is_ok(), "an existing record");
    drop(a);
    assert!(ledger.insert(description(3)).is_ok(), "a record went");
}

/// An output's description is recorded even when the clients' records fill the ledger
/// (`insert_own`), and an equal client description then shares that record.
#[test]
fn a_full_ledger_still_records_an_outputs_description() {
    let census = Census::default();
    let mut ledger = Descriptions::new(&census, 1);
    let _a = ledger.insert(description(1)).expect("room");
    assert_eq!(ledger.insert(description(2)).map(|_| ()), Err(LedgerFull));
    let output = ledger.insert_own(description(2));
    let client = ledger.insert(description(2)).expect("the output's record");
    assert_eq!(client.wide_identity(), output.wide_identity());
    assert_eq!(
        ledger.insert_own(description(2)).wide_identity(),
        output.wide_identity()
    );
}

/// The 32-bit identity of a record that went goes back; one given stays the record's.
#[test]
fn a_records_narrow_identity_stays_and_goes_back_with_it() {
    let census = Census::default();
    let mut ledger = Descriptions::with_narrow(&census, 2, 2);
    let a = ledger.insert(description(1)).expect("room");
    let b = ledger.insert(description(2)).expect("room");
    let (id_a, id_b) = (ledger.narrow_identity(&a), ledger.narrow_identity(&b));
    assert_eq!(ledger.narrow_identity(&a), id_a, "it stays");
    assert_ne!(id_a, id_b);
    drop(a);
    let c = ledger.insert(description(3)).expect("room");
    assert_eq!(ledger.narrow_identity(&c), id_a, "the one that went back");
}
