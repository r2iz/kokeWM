// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeMap;

use super::{
    Candidate, MirrorFallback, MirrorProblem, MirrorWish, Mirroring, check, mirrors_itself, problem,
};
use crate::app::corrections::CorrectionFiles;
use crate::app::profiles::{HeadMatch, OutputSettings, Profile};
use crate::output::configure::{HeadId, HeadIdentity, Shows};

const A: HeadId = HeadId(1);
const B: HeadId = HeadId(2);
const C: HeadId = HeadId(3);

fn identity(connector: &str) -> HeadIdentity {
    HeadIdentity {
        make: "Maker".into(),
        model: format!("model of {connector}"),
        serial: String::new(),
        connector: connector.into(),
    }
}

fn connector(name: &str) -> HeadMatch {
    HeadMatch {
        connector: Some(name.into()),
        ..HeadMatch::default()
    }
}

fn of(name: &str) -> Option<MirrorWish> {
    Some(MirrorWish::Of(connector(name)))
}

/// The heads A, B and C (on connectors of these names), each on or off with its wish.
fn heads<'a>(
    identities: &'a [HeadIdentity],
    wanted: &[(HeadId, bool, Option<MirrorWish>)],
) -> Vec<Candidate<'a>> {
    wanted
        .iter()
        .map(|(head, enabled, mirror)| Candidate {
            head: *head,
            identity: &identities[head.0 as usize - 1],
            enabled: *enabled,
            mirror: mirror.clone(),
            alone: true,
            fallback: MirrorFallback::Normal,
        })
        .collect()
}

fn identities() -> Vec<HeadIdentity> {
    ["A", "B", "C"].map(identity).to_vec()
}

fn shows(heads: &[Candidate<'_>]) -> BTreeMap<HeadId, Shows> {
    super::shows(heads)
}

#[test]
fn a_head_shows_the_head_it_mirrors_while_that_is_there() {
    let ids = identities();
    let both = heads(&ids, &[(A, true, None), (B, true, of("A"))]);
    assert_eq!(
        shows(&both),
        BTreeMap::from([(A, Shows::Desktop), (B, Shows::Mirror(A))])
    );
    assert_eq!(problem(&both, B), None);

    let off = heads(&ids, &[(A, false, None), (B, true, of("A"))]);
    assert_eq!(shows(&off)[&B], Shows::Desktop, "turned off");
    assert_eq!(problem(&off, B), Some(MirrorProblem::Off("A".into())));

    let unplugged = heads(&ids, &[(B, true, of("A"))]);
    assert_eq!(shows(&unplugged)[&B], Shows::Desktop, "unplugged");
    assert_eq!(problem(&unplugged, B), None);
}

#[test]
fn without_the_head_it_mirrors_it_shows_black_if_asked() {
    let ids = identities();
    let mut unplugged = heads(&ids, &[(B, true, of("A"))]);
    unplugged[0].fallback = MirrorFallback::Black;
    assert_eq!(shows(&unplugged)[&B], Shows::Black);

    let mut none = heads(&ids, &[(B, true, None)]);
    none[0].fallback = MirrorFallback::Black;
    assert_eq!(shows(&none)[&B], Shows::Desktop, "it mirrors none");
}

#[test]
fn several_heads_mirror_one() {
    let ids = identities();
    let all = heads(
        &ids,
        &[(A, true, of("C")), (B, true, of("C")), (C, true, None)],
    );
    assert_eq!(
        shows(&all),
        BTreeMap::from([
            (A, Shows::Mirror(C)),
            (B, Shows::Mirror(C)),
            (C, Shows::Desktop)
        ])
    );
}

/// The heads of a chain or a cycle show the desktop, as the user's file could not tell.
#[test]
fn a_mirror_is_not_mirrored() {
    let ids = identities();
    let chain = heads(
        &ids,
        &[(A, true, of("B")), (B, true, of("C")), (C, true, None)],
    );
    assert_eq!(shows(&chain)[&A], Shows::Desktop);
    assert_eq!(shows(&chain)[&B], Shows::Mirror(C));
    assert_eq!(problem(&chain, A), Some(MirrorProblem::Chain("B".into())));
    assert_eq!(
        problem(&chain, B),
        Some(MirrorProblem::Mirrored("A".into()))
    );

    let waiting = heads(&ids, &[(A, true, of("B")), (B, true, of("C"))]);
    assert_eq!(
        shows(&waiting),
        BTreeMap::from([(A, Shows::Desktop), (B, Shows::Desktop)]),
        "the same whether C is there or not"
    );

    let cycle = heads(&ids, &[(A, true, of("B")), (B, true, of("A"))]);
    assert_eq!(
        shows(&cycle),
        BTreeMap::from([(A, Shows::Desktop), (B, Shows::Desktop)])
    );
    assert_eq!(problem(&cycle, A), Some(MirrorProblem::Cycle("B".into())));

    let mut itself = heads(&ids, &[(A, true, of("A")), (B, true, of("A"))]);
    assert!(mirrors_itself(&itself, &itself[0]), "told of");
    assert!(!mirrors_itself(&itself, &itself[1]));
    itself[0].alone = false;
    assert!(!mirrors_itself(&itself, &itself[0]), "a profile for both");
    assert_eq!(
        shows(&itself),
        BTreeMap::from([(A, Shows::Desktop), (B, Shows::Mirror(A))])
    );
    assert_eq!(problem(&itself, A), Some(MirrorProblem::Itself));
}

/// What an output that is turned off is to mirror binds no other output, and it cannot start to
/// mirror one while it is off.
#[test]
fn an_output_that_is_off_mirrors_none() {
    let ids = identities();
    let off = heads(
        &ids,
        &[(A, true, of("C")), (B, false, of("A")), (C, true, None)],
    );
    assert_eq!(shows(&off)[&A], Shows::Mirror(C));
    assert_eq!(problem(&off, A), None);
    assert_eq!(
        problem(&off, B),
        Some(MirrorProblem::Chain("A".into())),
        "nor once it is on"
    );

    let off = heads(&ids, &[(A, true, None), (B, false, of("A"))]);
    assert_eq!(problem(&off, B), Some(MirrorProblem::Disabled));
    let none = heads(&ids, &[(A, true, None), (B, false, None)]);
    assert_eq!(problem(&none, B), None, "it stops mirroring");
}

#[test]
fn a_wish_that_matches_several_heads_takes_one_that_is_on() {
    let ids = identities();
    let maker = Some(MirrorWish::Of(HeadMatch {
        make: Some("Maker".into()),
        ..HeadMatch::default()
    }));
    let all = heads(&ids, &[(A, true, maker), (B, false, None), (C, true, None)]);
    assert_eq!(shows(&all)[&A], Shows::Mirror(C));

    let maker = all[0].mirror.clone();
    let chained = heads(
        &ids,
        &[
            (A, true, maker.clone()),
            (B, true, of("C")),
            (C, true, None),
        ],
    );
    assert_eq!(shows(&chained)[&A], Shows::Mirror(C), "B mirrors itself");
    let only = heads(&ids, &[(A, true, maker), (B, true, of("C"))]);
    assert_eq!(problem(&only, A), Some(MirrorProblem::Chain("B".into())));
}

fn profile(matcher: HeadMatch, wish: Option<MirrorWish>) -> Profile {
    Profile {
        matcher,
        settings: OutputSettings::default(),
        correction: CorrectionFiles::default(),
        mirror: Mirroring {
            wish,
            fallback: None,
        },
    }
}

fn product(model: &str, serial: Option<&str>) -> HeadMatch {
    HeadMatch {
        make: Some("Maker".into()),
        model: Some(model.into()),
        serial: serial.map(Into::into),
        connector: None,
    }
}

#[test]
fn a_files_certain_chains_and_cycles_are_found() {
    let output = |n: usize| format!("[[output]] {n}");
    for (profiles, expected) in [
        (vec![profile(connector("A"), of("B"))], vec![]),
        (
            vec![
                profile(connector("A"), of("B")),
                profile(connector("B"), None),
                profile(connector("C"), of("B")),
            ],
            vec![],
        ),
        (
            vec![profile(connector("A"), of("A"))],
            vec![(0, MirrorProblem::Itself)],
        ),
        (
            vec![
                profile(connector("A"), of("B")),
                profile(connector("B"), of("C")),
            ],
            vec![(0, MirrorProblem::Chain(output(2)))],
        ),
        (
            vec![
                profile(connector("A"), of("B")),
                profile(connector("B"), of("A")),
            ],
            vec![
                (0, MirrorProblem::Cycle(output(2))),
                (1, MirrorProblem::Cycle(output(1))),
            ],
        ),
        (
            vec![
                profile(connector("A"), of("B")),
                profile(connector("B"), Some(MirrorWish::Off)),
            ],
            vec![],
        ),
        // Every head of the model mirrors the one with this serial, but itself.
        (
            vec![profile(
                product("X", None),
                Some(MirrorWish::Of(product("X", Some("1")))),
            )],
            vec![],
        ),
        // Serial 1 has a profile of its own, which mirrors none.
        (
            vec![
                profile(connector("A"), Some(MirrorWish::Of(product("X", None)))),
                profile(product("X", None), of("C")),
                profile(product("X", Some("1")), None),
            ],
            vec![],
        ),
        (
            vec![
                profile(
                    connector("A"),
                    Some(MirrorWish::Of(product("X", Some("1")))),
                ),
                profile(product("X", None), Some(MirrorWish::Of(product("Y", None)))),
            ],
            vec![(0, MirrorProblem::Chain(output(2)))],
        ),
        // Serial 1 may be on C, which every head of the model mirrors but itself.
        (
            vec![
                profile(
                    connector("A"),
                    Some(MirrorWish::Of(product("X", Some("1")))),
                ),
                profile(product("X", None), of("C")),
            ],
            vec![],
        ),
    ] {
        assert_eq!(check(&profiles), expected, "{profiles:?}");
    }
}
