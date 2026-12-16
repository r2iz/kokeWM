// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use proptest::prelude::*;

use super::{WindowId, WindowRegistry};

/// A window is named in kokewm's log by its slot and generation alone, with no space (the
/// report's field parser splits on spaces).
#[test]
fn a_window_id_displays_as_its_slot_and_generation() {
    assert_eq!(WindowId::from_parts(3, 1).to_string(), "3.1");
    assert_eq!(WindowId::from_parts(0, 12).to_string(), "0.12");
}

#[test]
fn inserted_window_is_found_by_its_id() {
    let mut registry = WindowRegistry::new();
    let a = registry.insert("a");
    let b = registry.insert("b");

    assert_eq!(registry.get(a), Some(&"a"));
    assert_eq!(registry.get(b), Some(&"b"));
    assert_eq!(registry.len(), 2);
}

#[test]
fn removed_id_is_stale_for_get_and_remove() {
    let mut registry = WindowRegistry::new();
    let a = registry.insert("a");

    assert_eq!(registry.remove(a), Some("a"));
    assert_eq!(registry.get(a), None);
    assert_eq!(registry.get_mut(a), None);
    assert_eq!(registry.remove(a), None);
    assert!(registry.is_empty());
}

#[test]
fn stale_id_does_not_resolve_to_the_window_reusing_its_slot() {
    let mut registry = WindowRegistry::new();
    let old = registry.insert("old");
    registry.remove(old);
    let new = registry.insert("new");

    assert_ne!(old, new);
    assert_eq!(registry.get(old), None);
    assert_eq!(registry.remove(old), None);
    assert_eq!(registry.get(new), Some(&"new"));
}

#[test]
fn slot_at_the_last_generation_is_retired_instead_of_reused() {
    let mut registry = WindowRegistry::new();
    let first = registry.insert("first");
    registry.slots[first.index as usize].generation = u32::MAX;
    let last = WindowId {
        index: first.index,
        generation: u32::MAX,
    };

    assert_eq!(registry.remove(last), Some("first"));
    let next = registry.insert("next");

    assert_ne!(next.index, first.index);
    assert_eq!(registry.get(last), None);
    assert_eq!(registry.get(next), Some(&"next"));
    assert_eq!(registry.len(), 1);
}

#[test]
fn insert_into_an_exhausted_index_space_panics_without_counting_a_window() {
    let mut registry = WindowRegistry::new();
    registry.last_index = 0;
    let only = registry.insert("only");

    let overflow = catch_unwind(AssertUnwindSafe(|| registry.insert("overflow")));

    assert!(overflow.is_err());
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.iter().count(), 1);
    assert_eq!(registry.remove(only), Some("only"));
    assert!(registry.is_empty());
}

#[test]
fn iter_visits_live_windows_in_slot_order() {
    let mut registry = WindowRegistry::new();
    let a = registry.insert('a');
    let b = registry.insert('b');
    let c = registry.insert('c');
    registry.remove(a);
    let d = registry.insert('d');

    let seen: Vec<_> = registry.iter().collect();

    assert_eq!(seen, vec![(d, &'d'), (b, &'b'), (c, &'c')]);
}

#[test]
fn get_mut_changes_the_payload() {
    let mut registry = WindowRegistry::new();
    let a = registry.insert(1);

    *registry.get_mut(a).unwrap() += 1;

    assert_eq!(registry.get(a), Some(&2));
}

#[derive(Debug, Clone)]
enum Op {
    Insert(u8),
    /// Removes the n-th id ever issued (modulo their number), live or stale.
    Remove(usize),
    /// Mutates the n-th id ever issued (modulo their number), live or stale.
    Bump(usize),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        any::<u8>().prop_map(Op::Insert),
        any::<usize>().prop_map(Op::Remove),
        any::<usize>().prop_map(Op::Bump),
    ]
}

proptest! {
    #[test]
    fn registry_behaves_like_a_map_of_never_reused_ids(ops in prop::collection::vec(op(), 0..200)) {
        let mut registry = WindowRegistry::new();
        let mut issued: Vec<WindowId> = Vec::new();
        let mut model: BTreeMap<WindowId, u8> = BTreeMap::new();

        for op in ops {
            match op {
                Op::Insert(payload) => {
                    let id = registry.insert(payload);
                    prop_assert!(!issued.contains(&id), "id {id:?} issued twice");
                    issued.push(id);
                    model.insert(id, payload);
                }
                Op::Remove(n) if !issued.is_empty() => {
                    let id = issued[n % issued.len()];
                    prop_assert_eq!(registry.remove(id), model.remove(&id));
                }
                Op::Bump(n) if !issued.is_empty() => {
                    let id = issued[n % issued.len()];
                    let got = registry.get_mut(id).map(|p| { *p = p.wrapping_add(1); *p });
                    let want = model.get_mut(&id).map(|p| { *p = p.wrapping_add(1); *p });
                    prop_assert_eq!(got, want);
                }
                Op::Remove(_) | Op::Bump(_) => {}
            }

            prop_assert_eq!(registry.len(), model.len());
            prop_assert_eq!(registry.is_empty(), model.is_empty());
            for id in &issued {
                prop_assert_eq!(registry.get(*id), model.get(id));
            }
            let mut in_slot_order: Vec<(WindowId, u8)> = model.iter().map(|(id, p)| (*id, *p)).collect();
            in_slot_order.sort_by_key(|(id, _)| id.index);
            let seen: Vec<(WindowId, u8)> = registry.iter().map(|(id, p)| (id, *p)).collect();
            prop_assert_eq!(seen, in_slot_order);
        }
    }
}
