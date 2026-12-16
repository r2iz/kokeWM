// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: the declared overview modes as batches change them (m7-stage4-freeze 3's way of
//! applying a batch, as the effects' and simulations' sets have it).

use koke_policy::contract::{DeclarationKind, DeclarationRefusal, DeclareOverview, OverviewModeId};
use koke_policy::overview::{InvalidOverview, MAX_OVERVIEW_MODES, OverviewChange};

use super::{OverviewCheck, OverviewSet, ShapeOnly};
use crate::app::overview::modes::sample;

/// The sample's mode 1 as id `id`, its background `background` (which tells versions apart).
pub(crate) fn mode(id: u32, background: u32) -> DeclareOverview {
    let mut declare = sample::modes()
        .into_iter()
        .next()
        .expect("the sample's first mode");
    declare.id = OverviewModeId(id);
    declare.body.as_mut().expect("a body").background = background;
    declare
}

fn declare(index: u32, declare: DeclareOverview) -> OverviewChange {
    OverviewChange::Declare {
        index,
        declare: Box::new(declare),
    }
}

fn forget(index: u32, id: u32) -> OverviewChange {
    declare(
        index,
        DeclareOverview {
            id: OverviewModeId(id),
            body: None,
            default_package: false,
            revision: 0,
        },
    )
}

fn background_of(set: &OverviewSet, id: u32) -> Option<u32> {
    set.mode(OverviewModeId(id))
        .and_then(|d| d.body.as_ref())
        .map(|b| b.background)
}

/// Refuses the bodies of one background.
struct Refusing(u32);

impl OverviewCheck for Refusing {
    fn check(&self, declare: &DeclareOverview) -> Result<(), String> {
        match &declare.body {
            Some(body) if body.background == self.0 => Err("refused".into()),
            _ => Ok(()),
        }
    }
}

#[test]
fn a_batch_declares_replaces_and_forgets_modes() {
    let set = OverviewSet::default()
        .apply(
            &[declare(0, mode(1, 10)), declare(1, mode(2, 20))],
            &ShapeOnly,
        )
        .set;
    assert_eq!(set.len(), 2);
    let applied = set.apply(&[declare(0, mode(1, 11)), forget(1, 2)], &ShapeOnly);
    assert!(applied.refused.is_empty());
    assert_eq!(background_of(&applied.set, 1), Some(11));
    assert_eq!(background_of(&applied.set, 2), None);
}

/// A reset forgets every id the batch does not declare again after it.
#[test]
fn a_reset_forgets_what_the_batch_leaves_out() {
    let set = OverviewSet::default()
        .apply(
            &[declare(0, mode(1, 10)), declare(1, mode(2, 20))],
            &ShapeOnly,
        )
        .set;
    let applied = set.apply(
        &[OverviewChange::Reset, declare(1, mode(2, 21))],
        &ShapeOnly,
    );
    assert_eq!(background_of(&applied.set, 1), None);
    assert_eq!(background_of(&applied.set, 2), Some(21));
}

/// J-6351: a body the check refuses is told (OVERVIEW, INVALID, its place and id) and kept out
/// of the set: the id's body before the batch stays, a reset in the batch notwithstanding;
/// an id it had none of stays without one.
#[test]
fn a_refused_body_keeps_the_one_before_the_batch() {
    let set = OverviewSet::default()
        .apply(&[declare(0, mode(1, 10))], &ShapeOnly)
        .set;
    let applied = set.apply(
        &[
            OverviewChange::Reset,
            declare(1, mode(1, 99)),
            declare(2, mode(3, 99)),
        ],
        &Refusing(99),
    );
    assert_eq!(background_of(&applied.set, 1), Some(10));
    assert_eq!(background_of(&applied.set, 3), None);
    let told: Vec<_> = applied
        .refused
        .iter()
        .map(|r| (r.kind, r.index, r.reason, r.declared_id))
        .collect();
    assert_eq!(
        told,
        [
            (
                DeclarationKind::Overview,
                1,
                Some(DeclarationRefusal::Invalid),
                Some(1)
            ),
            (
                DeclarationKind::Overview,
                2,
                Some(DeclarationRefusal::Invalid),
                Some(3)
            ),
        ]
    );
}

/// A declaration koke-policy refused by its shape (told by koke-policy) keeps the id's body
/// before the batch, as one the check refuses does.
#[test]
fn a_wrong_shape_keeps_the_one_before_the_batch() {
    let set = OverviewSet::default()
        .apply(&[declare(0, mode(1, 10))], &ShapeOnly)
        .set;
    let applied = set.apply(
        &[
            declare(0, mode(1, 11)),
            OverviewChange::Refused {
                index: 1,
                id: OverviewModeId(1),
                why: InvalidOverview::NoFrame,
            },
        ],
        &ShapeOnly,
    );
    assert_eq!(background_of(&applied.set, 1), Some(10));
    assert!(applied.refused.is_empty(), "koke-policy told it");
}

/// The cap of [`MAX_OVERVIEW_MODES`] holds across batches: a batch that leaves more keeps the
/// whole set before it and refuses each mode it declared.
#[test]
fn more_modes_than_the_cap_keep_the_set_before_the_batch() {
    let full: Vec<_> = (0..MAX_OVERVIEW_MODES as u32)
        .map(|i| declare(i, mode(i + 1, 10)))
        .collect();
    let set = OverviewSet::default().apply(&full, &ShapeOnly);
    assert!(set.refused.is_empty());
    assert_eq!(set.set.len(), MAX_OVERVIEW_MODES);
    let over = set.set.apply(
        &[declare(0, mode(1, 11)), declare(1, mode(100, 10))],
        &ShapeOnly,
    );
    assert_eq!(over.set, set.set, "the set before the batch");
    let ids: Vec<_> = over.refused.iter().map(|r| r.declared_id).collect();
    assert_eq!(ids, [Some(1), Some(100)]);
}

/// The default package's mark: the modes that carry it.
#[test]
fn the_default_package_s_modes_are_those_of_its_mark() {
    let mut marked = mode(2, 20);
    marked.default_package = true;
    let set = OverviewSet::default()
        .apply(&[declare(0, mode(1, 10)), declare(1, marked)], &ShapeOnly)
        .set;
    let ids: Vec<u32> = set.default_package().iter().map(|d| d.id.0).collect();
    assert_eq!(ids, [2]);
}
