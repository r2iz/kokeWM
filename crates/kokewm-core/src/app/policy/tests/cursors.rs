// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the policy's cursors through the contract (m6-plan 4.8, J-4653): a host of the third
//! stage declares a cursor in a batch (checked after it by `koke_policy::cursor`, refusals
//! told as `DeclarationsRefused` of kind CURSOR), forgets it, resets it, and the scenes of
//! ADR-022 decision 15 (a handover keeps the host's cursors and what it declares meanwhile
//! while the plain cursor shows, GiveUp and the Welcome of a host of the second stage forget
//! them).

use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiNodeId, UiStyle};
use koke_policy::contract::{
    Command, CursorDecl, CursorForm, CursorId, CursorLook, CursorScope, DeclarationKind,
    DeclarationRefusal, DeclareCursor, DeclareImage, Event, FromPolicy, Point, ToPolicy,
};

use super::{FakePolicy, Hosted};
use crate::app::policy::images::ImageKey;
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fixture::Fixture;

fn tier3() -> Hosted {
    let mut hosted = Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        3,
    );
    hosted.fixture.pointer_at(100.0, 100.0);
    hosted
}

/// An 8x8 image of `fill` at scale 1.
fn image(fill: u8) -> DeclareImage {
    let rgba = vec![fill; 8 * 8 * 4];
    DeclareImage {
        key: ImageKey::of(8, 8, 120, &rgba).as_bytes().to_vec(),
        width: 8,
        height: 8,
        scale120: 120,
        rgba,
    }
}

fn declare(id: u32, look: CursorLook, form: CursorForm) -> Command {
    Command::DeclareCursor(Box::new(DeclareCursor {
        id: CursorId(id),
        cursor: Some(CursorDecl {
            look,
            hotspot: Point { x: 2.0, y: 3.0 },
            scope: CursorScope::Everywhere,
            form,
            brightness: 0.0,
            live: None,
        }),
    }))
}

fn forget(id: u32) -> Command {
    Command::DeclareCursor(Box::new(DeclareCursor {
        id: CursorId(id),
        cursor: None,
    }))
}

/// The host declares `image` (and the loop reads it).
fn hold(hosted: &mut Hosted, image: &DeclareImage) {
    hosted.host.send(FromPolicy::DeclareImage(image.clone()));
    assert!(hosted.readable());
}

/// What the output shows of the policy's cursors now: whether one shows, whether it replaces
/// the plain cursor, the first byte of its picture, and whether the plain cursor is drawn.
fn shown(hosted: &mut Hosted) -> Option<(bool, u8, bool)> {
    let id = hosted.fixture.output_id();
    let plain = hosted.fixture.state_mut().scene_cursor(id).is_some();
    hosted
        .fixture
        .state_mut()
        .scene_cursor_decoration(id)
        .map(|d| (d.replaces, d.picture.pixels[0], plain))
}

/// The cursor refusals kokeWM told the host since it last read: their places, reasons and
/// images.
fn refusals(hosted: &mut Hosted) -> Vec<(u32, Option<DeclarationRefusal>, Vec<u8>)> {
    hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(Event::DeclarationsRefused(refused)) => Some(refused),
            _ => None,
        })
        .flatten()
        .filter(|r| r.kind == DeclarationKind::Cursor)
        .map(|r| (r.index, r.reason, r.image))
        .collect()
}

/// A batch's `DeclareCursor` shows its cursor (the contract's brightness 0 as 1.0, its
/// hotspot on the pointer); one naming an image kokeWM does not hold is refused, its key
/// told, and changes nothing; one without a look forgets its cursor; `ResetDeclarations`
/// forgets them all.
#[test]
fn a_hosts_cursors_show_and_their_refusals_are_told() {
    let mut hosted = tier3();
    let held = image(7);
    hold(&mut hosted, &held);
    hosted.send(vec![declare(
        1,
        CursorLook::Image(held.key.clone()),
        CursorForm::Replace,
    )]);
    assert_eq!(shown(&mut hosted), Some((true, 7, false)), "replacing");
    let id = hosted.fixture.output_id();
    let decoration = hosted
        .fixture
        .state_mut()
        .scene_cursor_decoration(id)
        .expect("shown");
    assert_eq!(
        (decoration.rect.origin().x(), decoration.rect.origin().y()),
        (98.0, 97.0),
        "its hotspot on the pointer"
    );
    assert_eq!(decoration.brightness, 1.0, "the contract's 0");
    assert_eq!(refusals(&mut hosted), []);

    let unknown = image(8);
    hosted.send(vec![
        Command::ResetDeclarations,
        declare(1, CursorLook::Image(held.key.clone()), CursorForm::Decorate),
        declare(
            2,
            CursorLook::Image(unknown.key.clone()),
            CursorForm::Replace,
        ),
    ]);
    assert_eq!(
        refusals(&mut hosted),
        [(
            2,
            Some(DeclarationRefusal::UnknownImage),
            unknown.key.clone()
        )]
    );
    assert_eq!(
        shown(&mut hosted),
        Some((false, 7, true)),
        "cursor 1 decorates after the reset, cursor 2 refused"
    );

    hosted.send(vec![forget(1)]);
    assert_eq!(shown(&mut hosted), None, "forgotten");
    hosted.send(vec![declare(
        3,
        CursorLook::Image(held.key.clone()),
        CursorForm::Decorate,
    )]);
    assert!(shown(&mut hosted).is_some());
    hosted.send(vec![Command::ResetDeclarations]);
    assert_eq!(shown(&mut hosted), None, "reset: the plain cursor");
}

/// A cursor's look may be a tree (C4): it shows its raster at the output's scale, with the
/// images it names held (one it names that kokeWM does not hold is refused).
#[test]
fn a_hosts_tree_cursor_shows_its_raster() {
    let mut hosted = tier3();
    let tree = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(6.0)),
            height: Some(UiLength::Px(4.0)),
            fill: Some(UiFill::Solid(0x0000_FFFF)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    hosted.send(vec![declare(
        1,
        CursorLook::Tree(Box::new(tree)),
        CursorForm::Replace,
    )]);
    let id = hosted.fixture.output_id();
    let shown = hosted
        .fixture
        .state_mut()
        .scene_cursor_decoration(id)
        .expect("the tree's cursor");
    assert_eq!(
        (shown.picture.size.w(), shown.picture.size.h()),
        (6, 4),
        "its raster at scale 1"
    );
    assert_eq!(&shown.picture.pixels[..4], [255, 0, 0, 255], "blue");
    assert_eq!(refusals(&mut hosted), []);
}

/// ADR-022 decision 15: while the user hands the policy over the plain cursor shows, the
/// host's cursors kept with what it declares meanwhile; handed back, they show again. GiveUp
/// forgets them, and so does the Welcome of a host of the second stage (which can neither
/// declare nor reset one), also of those kept by a handover.
#[test]
fn the_scenes_of_the_declarations_keep_or_forget_the_cursors() {
    let mut hosted = tier3();
    let first = image(1);
    let second = image(2);
    hold(&mut hosted, &first);
    hold(&mut hosted, &second);
    hosted.send(vec![declare(
        1,
        CursorLook::Image(first.key.clone()),
        CursorForm::Replace,
    )]);
    assert_eq!(shown(&mut hosted), Some((true, 1, false)));

    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(
        shown(&mut hosted),
        None,
        "the plain cursor while handed over"
    );
    hosted.send(vec![declare(
        1,
        CursorLook::Image(second.key.clone()),
        CursorForm::Decorate,
    )]);
    assert_eq!(shown(&mut hosted), None, "kept, not shown");
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(
        shown(&mut hosted),
        Some((false, 2, true)),
        "what it declared meanwhile"
    );

    hosted.fixture.state_mut().policy_given_up();
    assert_eq!(shown(&mut hosted), None, "GiveUp: the plain cursor");

    let mut hosted = tier3();
    hold(&mut hosted, &first);
    hosted.send(vec![declare(
        1,
        CursorLook::Image(first.key.clone()),
        CursorForm::Replace,
    )]);
    hosted.fixture.state_mut().toggle_policy_fallback();
    reconnect(&mut hosted, 2);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(shown(&mut hosted), None, "a host of the second stage");

    let mut hosted = tier3();
    hold(&mut hosted, &first);
    hosted.send(vec![declare(
        1,
        CursorLook::Image(first.key.clone()),
        CursorForm::Replace,
    )]);
    reconnect(&mut hosted, 2);
    assert_eq!(shown(&mut hosted), None, "welcomed in version 2");
}

/// The host is replaced by one of `version`.
fn reconnect(hosted: &mut Hosted, version: u32) {
    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    hosted.version = version;
    let _world = hosted.connect(ours);
}

/// J-4593 through the contract: among cursors of one rank the first in the host's set
/// shows, and one forgotten and declared again in a batch goes last there.
#[test]
fn a_cursor_forgotten_and_declared_again_goes_last() {
    let mut hosted = tier3();
    let first = image(1);
    let second = image(2);
    hold(&mut hosted, &first);
    hold(&mut hosted, &second);
    hosted.send(vec![
        declare(1, CursorLook::Image(first.key.clone()), CursorForm::Replace),
        declare(
            2,
            CursorLook::Image(second.key.clone()),
            CursorForm::Replace,
        ),
    ]);
    assert_eq!(
        shown(&mut hosted),
        Some((true, 1, false)),
        "the first declared"
    );
    hosted.send(vec![
        forget(1),
        declare(1, CursorLook::Image(first.key.clone()), CursorForm::Replace),
    ]);
    assert_eq!(shown(&mut hosted), Some((true, 2, false)), "1 went last");
}

/// app::policy::images: the declaration set kept while the policy is handed over pins its
/// images as the current one does, so the store does not let go of a kept cursor's image
/// past its unpinned budget meanwhile (the host, told of the eviction, has no reason to name
/// it again: its cursor is declared), and the cursor shows again when it is handed back.
#[test]
fn a_kept_cursors_image_stays_while_handed_over() {
    let mut hosted = tier3();
    let first = image(1);
    hold(&mut hosted, &first);
    hosted.send(vec![declare(
        1,
        CursorLook::Image(first.key.clone()),
        CursorForm::Replace,
    )]);
    assert_eq!(shown(&mut hosted), Some((true, 1, false)));

    // Past the 16 MiB of unpinned images: 65 of 256x256.
    let flood = |hosted: &mut Hosted, round: u32| {
        let others = (0..65u32).map(|n| {
            let mut rgba = vec![0u8; 256 * 256 * 4];
            rgba[..4].copy_from_slice(&n.to_le_bytes());
            rgba[4..8].copy_from_slice(&round.to_le_bytes());
            DeclareImage {
                key: ImageKey::of(256, 256, 120, &rgba).as_bytes().to_vec(),
                width: 256,
                height: 256,
                scale120: 120,
                rgba,
            }
        });
        hosted.fixture.state_mut().restore_policy_images(others);
        hosted.fixture.state_mut().trim_policy_images();
    };

    hosted.fixture.state_mut().toggle_policy_fallback();
    flood(&mut hosted, 0);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(
        shown(&mut hosted),
        Some((true, 1, false)),
        "the kept cursor, its image held"
    );

    // One the host declares while handed over.
    hosted.fixture.state_mut().toggle_policy_fallback();
    let second = image(2);
    hold(&mut hosted, &second);
    hosted.send(vec![declare(
        1,
        CursorLook::Image(second.key.clone()),
        CursorForm::Replace,
    )]);
    flood(&mut hosted, 1);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(
        shown(&mut hosted),
        Some((true, 2, false)),
        "the cursor declared meanwhile, its image held"
    );
}
