// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the policy's cursors (m6-plan 4.8, C2): the scopes' priority table (a node's hover
//! over a window's over everywhere, the node nearest the pointer first, the first declared
//! among equals), what a declaration again and a forgetting do to the order, and the pins of
//! the images while their cursors are declared.

use koke_policy::contract::WindowRole::{self, Dialog, Normal};
use koke_policy::contract::ui::UiNodeId;
use koke_policy::contract::{DeclareImage, Event, Point, UiSlotId, WindowMatch};
use koke_resource::census::Census;

use super::{
    CursorDeclaration, CursorForm, CursorId, CursorRefused, CursorScope, DeclaredCursors,
    MAX_CURSORS, PointerOn, UiNodeRef,
};
use crate::app::cursor::look::Look;
use crate::app::policy::images::{ImageBudget, ImageKey, ImagePins, ImageStore};

fn key(seed: u8) -> ImageKey {
    ImageKey::of(1, 1, 120, &[seed; 4])
}

fn cursor(id: u32, scope: CursorScope) -> CursorDeclaration {
    CursorDeclaration {
        id: CursorId(id),
        look: Look::Image(key(1)),
        hotspot: Point { x: 0.0, y: 0.0 },
        scope,
        form: CursorForm::Replace,
        brightness: 1.0,
        live: None,
    }
}

fn windows(app_id: &str, roles: &[WindowRole]) -> CursorScope {
    CursorScope::Windows(WindowMatch {
        app_id: app_id.to_owned(),
        roles: roles.to_vec(),
    })
}

fn hover(slot: u32, node: u32) -> CursorScope {
    CursorScope::Hover(UiNodeRef {
        slot: UiSlotId(slot),
        node: UiNodeId(node),
    })
}

fn declared(cursors: impl IntoIterator<Item = CursorDeclaration>) -> DeclaredCursors {
    let mut declared = DeclaredCursors::default();
    for c in cursors {
        declared.declare(c, ImagePins::default()).expect("declared");
    }
    declared
}

fn nodes(ids: &[u32]) -> Vec<UiNodeId> {
    ids.iter().map(|&id| UiNodeId(id)).collect()
}

/// The window the pointer is on: its app id and role.
type OnWindow<'a> = Option<(&'a str, WindowRole)>;
/// The decoration the pointer is on: its slot and the nodes hovered, nearest first.
type OnNodes<'a> = Option<(u32, &'a [u32])>;

/// The id of the cursor that shows with the pointer on `window` and on the nodes `on` of a
/// slot's decoration, if any.
fn shown(declared: &DeclaredCursors, window: OnWindow<'_>, on: OnNodes<'_>) -> Option<u32> {
    let path = on.map(|(_, ids)| nodes(ids));
    let on = PointerOn {
        nodes: on
            .zip(path.as_deref())
            .map(|((slot, _), path)| (UiSlotId(slot), path)),
        window,
    };
    declared.shown(&on).map(|c| c.id.0)
}

/// The priority table (m6-plan 4.8; ADR-022 decision 14: a node's hover over a window's over
/// everywhere), each row with what the pointer is on and the cursor that shows. The
/// cursors: 1 everywhere, 2 on foot's windows, 3 on node 5 of slot 1, 4 on dialogs.
#[test]
fn the_scopes_rank_hover_over_window_over_everywhere() {
    let all = declared([
        cursor(1, CursorScope::Everywhere),
        cursor(2, windows("foot", &[])),
        cursor(3, hover(1, 5)),
        cursor(4, windows("", &[Dialog])),
    ]);
    let rows: [(&str, OnWindow<'_>, OnNodes<'_>, u32); 10] = [
        ("on nothing", None, None, 1),
        ("on foot", Some(("foot", Normal)), None, 2),
        ("on another app", Some(("mpv", Normal)), None, 1),
        ("on a dialog of another app", Some(("mpv", Dialog)), None, 4),
        (
            "on a dialog of foot: the first declared of the rank",
            Some(("foot", Dialog)),
            None,
            2,
        ),
        ("on node 5", Some(("foot", Normal)), Some((1, &[5, 1])), 3),
        (
            "on a node in node 5",
            Some(("mpv", Normal)),
            Some((1, &[7, 5, 1])),
            3,
        ),
        (
            "on node 5 of another slot",
            Some(("foot", Normal)),
            Some((2, &[5, 1])),
            2,
        ),
        (
            "on the root of the decoration",
            Some(("foot", Normal)),
            Some((1, &[1])),
            2,
        ),
        (
            "on the decoration of another app",
            Some(("mpv", Normal)),
            Some((1, &[1])),
            1,
        ),
    ];
    for (row, window, on, id) in rows {
        assert_eq!(shown(&all, window, on), Some(id), "{row}");
    }
}

/// Without a cursor of a rank the next rank's shows; with none, none.
#[test]
fn each_rank_alone() {
    let on_node = (1, [5u32, 1].as_slice());
    for (row, cursors, expected) in [
        (
            "hover only, on its node",
            vec![cursor(3, hover(1, 5))],
            Some(3),
        ),
        (
            "window only",
            vec![cursor(2, windows("foot", &[]))],
            Some(2),
        ),
        (
            "everywhere only",
            vec![cursor(1, CursorScope::Everywhere)],
            Some(1),
        ),
        ("none", Vec::new(), None),
    ] {
        let declared = declared(cursors);
        assert_eq!(
            shown(&declared, Some(("foot", Normal)), Some(on_node)),
            expected,
            "{row}"
        );
    }
    let hover_only = declared([cursor(3, hover(1, 5))]);
    assert_eq!(
        shown(&hover_only, Some(("foot", Normal)), None),
        None,
        "off its node"
    );
}

/// Of the hover cursors, the one of the node nearest the pointer shows, whatever their order;
/// of several on one node, the first declared.
#[test]
fn the_node_nearest_the_pointer_wins() {
    let declared = declared([
        cursor(1, hover(1, 1)),
        cursor(2, hover(1, 5)),
        cursor(3, hover(1, 5)),
    ]);
    assert_eq!(shown(&declared, None, Some((1, &[7, 5, 1]))), Some(2));
    assert_eq!(shown(&declared, None, Some((1, &[9, 1]))), Some(1));
}

/// A window match with an app id and roles matches only the windows of both; an empty one
/// any window (and nothing off the windows).
#[test]
fn a_window_match_reads_the_app_id_and_the_role() {
    let declared = declared([
        cursor(1, windows("foot", &[Dialog])),
        cursor(2, windows("", &[])),
    ]);
    assert_eq!(shown(&declared, Some(("foot", Dialog)), None), Some(1));
    assert_eq!(shown(&declared, Some(("foot", Normal)), None), Some(2));
    assert_eq!(shown(&declared, Some(("", Normal)), None), Some(2));
    assert_eq!(shown(&declared, None, None), None);
}

/// The same id declared again replaces its cursor in its place; a cursor forgotten and
/// declared again goes last; forgetting every cursor leaves the plain one.
#[test]
fn a_declaration_again_keeps_its_place() {
    let mut declared = declared([
        cursor(1, CursorScope::Everywhere),
        cursor(2, CursorScope::Everywhere),
    ]);
    assert_eq!(shown(&declared, None, None), Some(1));

    let mut again = cursor(1, CursorScope::Everywhere);
    again.form = CursorForm::Decorate;
    assert_eq!(
        declared.declare(again.clone(), ImagePins::default()),
        Ok(true)
    );
    assert_eq!(shown(&declared, None, None), Some(1), "in its place");
    assert_eq!(
        declared.shown(&PointerOn::default()).map(|c| c.form),
        Some(CursorForm::Decorate),
        "replaced"
    );
    assert_eq!(
        declared.declare(again.clone(), ImagePins::default()),
        Ok(false),
        "the same declaration changes nothing"
    );

    assert!(declared.forget(CursorId(1)));
    assert!(!declared.forget(CursorId(1)), "forgotten already");
    assert_eq!(shown(&declared, None, None), Some(2));
    assert_eq!(declared.declare(again, ImagePins::default()), Ok(true));
    assert_eq!(shown(&declared, None, None), Some(2), "declared again last");

    assert!(declared.clear());
    assert!(!declared.clear());
    assert_eq!(shown(&declared, None, None), None, "the plain cursor");
}

fn image(seed: u8) -> DeclareImage {
    let rgba = vec![seed; 4];
    DeclareImage {
        key: key(seed).as_bytes().to_vec(),
        width: 1,
        height: 1,
        scale120: 120,
        rgba,
    }
}

fn evicted(event: Option<Event>) -> Vec<Vec<u8>> {
    match event {
        Some(Event::ImagesEvicted { keys }) => keys,
        None => Vec::new(),
        Some(other) => panic!("not an eviction's notice: {other:?}"),
    }
}

/// m6-plan 3 の 52: a cursor's image stays in the store while the cursor is declared (its
/// pins), past the unpinned budget; once forgotten, replaced by a cursor of another image,
/// or cleared, it is evicted like any image nothing pins.
#[test]
fn a_declared_cursor_pins_its_image() {
    let census = Census::default();
    let mut store: ImageStore<()> = ImageStore::new(
        &census,
        ImageBudget {
            bytes: 64,
            unpinned_bytes: 0,
            images: 16,
        },
    );
    let mut declared = DeclaredCursors::default();
    let with_image = |id, seed| CursorDeclaration {
        look: Look::Image(key(seed)),
        ..cursor(id, CursorScope::Everywhere)
    };

    store.declare(image(1)).expect("held");
    store.declare(image(2)).expect("held");
    let pins = store.pin([key(1).as_bytes()]).expect("pinned");
    declared.declare(with_image(1, 1), pins).expect("declared");
    assert_eq!(
        evicted(store.trim()),
        [key(2).as_bytes().to_vec()],
        "unpinned"
    );
    assert!(
        store.image(key(1).as_bytes()).is_some(),
        "pinned by cursor 1"
    );

    store.declare(image(2)).expect("held");
    let pins = store.pin([key(2).as_bytes()]).expect("pinned");
    declared.declare(with_image(1, 2), pins).expect("declared");
    assert_eq!(
        evicted(store.trim()),
        [key(1).as_bytes().to_vec()],
        "cursor 1's earlier image"
    );
    assert!(
        store.image(key(2).as_bytes()).is_some(),
        "pinned by cursor 1 now"
    );

    declared.forget(CursorId(1));
    assert_eq!(
        evicted(store.trim()),
        [key(2).as_bytes().to_vec()],
        "forgotten"
    );

    store.declare(image(3)).expect("held");
    let pins = store.pin([key(3).as_bytes()]).expect("pinned");
    declared.declare(with_image(2, 3), pins).expect("declared");
    assert!(evicted(store.trim()).is_empty(), "pinned by cursor 2");
    declared.clear();
    assert_eq!(
        evicted(store.trim()),
        [key(3).as_bytes().to_vec()],
        "cleared"
    );
}

/// policy-v2-proto-sketch 7: at most 64 cursor ids at once. A new id past them is refused and
/// changes nothing; an id declared already may be declared again; one forgotten makes room.
#[test]
fn the_cursors_stop_at_64_ids() {
    assert_eq!(MAX_CURSORS, 64);
    let mut declared = DeclaredCursors::default();
    for id in 0..64 {
        assert!(declared.admits(CursorId(id)), "id {id}");
        assert_eq!(
            declared.declare(cursor(id, CursorScope::Everywhere), ImagePins::default()),
            Ok(true),
            "id {id}"
        );
    }
    assert!(!declared.admits(CursorId(64)), "a 65th id");
    assert_eq!(
        declared.declare(cursor(64, hover(1, 5)), ImagePins::default()),
        Err(CursorRefused::TooMany)
    );
    assert_eq!(
        shown(&declared, None, Some((1, &[5, 1]))),
        Some(0),
        "the 65th id is not declared"
    );

    assert!(declared.admits(CursorId(63)), "an id declared already");
    assert_eq!(
        declared.declare(cursor(63, hover(1, 5)), ImagePins::default()),
        Ok(true)
    );
    assert_eq!(shown(&declared, None, Some((1, &[5, 1]))), Some(63));

    assert!(declared.forget(CursorId(0)));
    assert!(declared.admits(CursorId(64)), "room again");
    assert_eq!(
        declared.declare(cursor(64, CursorScope::Everywhere), ImagePins::default()),
        Ok(true)
    );
    assert_eq!(shown(&declared, None, None), Some(1));
}

/// The app's cursors follow the order of the contract's set (`koke_policy::cursor`, where
/// one forgotten and declared again in a batch goes last): `reorder` puts them in the order
/// given, which decides among one rank.
#[test]
fn the_cursors_follow_the_order_they_are_given() {
    let mut declared = declared([
        cursor(1, CursorScope::Everywhere),
        cursor(2, CursorScope::Everywhere),
        cursor(3, CursorScope::Everywhere),
    ]);
    assert_eq!(shown(&declared, None, None), Some(1));
    assert!(declared.reorder(&[CursorId(2), CursorId(3), CursorId(1)]));
    assert!(
        !declared.reorder(&[CursorId(2), CursorId(3), CursorId(1)]),
        "once"
    );
    assert_eq!(
        declared.ids().collect::<Vec<_>>(),
        [CursorId(2), CursorId(3), CursorId(1)]
    );
    assert_eq!(shown(&declared, None, None), Some(2));
}

/// A replacement never hides the plain cursor with nothing drawn (J-4653): a tree of which
/// kokeWM draws nothing (a text alone: a cursor's raster leaves texts out, C4) makes no
/// replacement; the same tree as a decoration, or a replacement with a fill, makes a cursor.
#[test]
fn a_replacement_kokewm_draws_nothing_of_makes_no_cursor() {
    use koke_policy::contract::ui::{UiContent, UiFill, UiNode, UiStyle, UiText};
    use koke_policy::contract::{CursorDecl, CursorLook};

    use super::NoLook;

    let decl = |root: UiNode, form| CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot: Point { x: 0.0, y: 0.0 },
        scope: CursorScope::Everywhere,
        form,
        brightness: 0.0,
        live: None,
    };
    let text = UiNode {
        content: UiContent::Text(UiText::Literal("A".into())),
        ..UiNode::new(UiNodeId(1))
    };
    let filled = UiNode {
        style: Some(UiStyle {
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };

    let blank = CursorDeclaration::of(CursorId(1), &decl(text.clone(), CursorForm::Replace));
    assert!(
        matches!(blank, Err(NoLook::DrawsNothing)),
        "a replacement of a text alone: {blank:?}"
    );
    assert!(CursorDeclaration::of(CursorId(1), &decl(text, CursorForm::Decorate)).is_ok());
    assert!(CursorDeclaration::of(CursorId(1), &decl(filled, CursorForm::Replace)).is_ok());
}

/// CP-M6-4's second run (a tree's pictures at five or more scales; J-4681): a tree's
/// pictures are kept at each scale the outputs draw it at, however many (five outputs of
/// five scales draw it again and again without rasterizing it again), and those of the scales
/// no output draws at any more go ([`DeclaredCursors::retain_scales`]).
#[test]
fn a_trees_pictures_are_kept_at_each_scale_the_outputs_draw_at() {
    use std::rc::Rc;

    use koke_geom::Scale120;
    use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiStyle};

    use crate::app::cursor::look::TreeLook;

    let root = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(8.0)),
            height: Some(UiLength::Px(8.0)),
            fill: Some(UiFill::Solid(0xFFFF_FFFF)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let tree = TreeLook::new(&root).expect("a look");
    let mut declared = declared([CursorDeclaration {
        look: Look::Tree(Rc::new(tree)),
        ..cursor(1, CursorScope::Everywhere)
    }]);
    let store: ImageStore<()> = ImageStore::new(
        &Census::default(),
        ImageBudget {
            bytes: 1 << 20,
            unpinned_bytes: 1 << 20,
            images: 16,
        },
    );
    let scales: Vec<Scale120> = [120, 150, 180, 240, 300]
        .into_iter()
        .map(|wire| Scale120::from_wire(wire).expect("a scale"))
        .collect();
    let picture = |declared: &mut DeclaredCursors, scale: Scale120| {
        declared
            .picture(CursorId(1), scale, &store)
            .expect("a picture")
            .pixels
    };
    let first: Vec<Rc<[u8]>> = scales.iter().map(|&s| picture(&mut declared, s)).collect();
    for round in 0..2 {
        for (scale, made) in scales.iter().zip(&first) {
            assert!(
                Rc::ptr_eq(&picture(&mut declared, *scale), made),
                "round {round}: {scale:?} drawn again is not rasterized again"
            );
        }
    }
    declared.retain_scales(&scales[..2]);
    assert!(
        Rc::ptr_eq(&picture(&mut declared, scales[0]), &first[0]),
        "a scale an output draws at is kept"
    );
    assert!(
        !Rc::ptr_eq(&picture(&mut declared, scales[4]), &first[4]),
        "one no output draws at went"
    );
}

/// m8-plan 3.2, J-8434: a live cursor's declaration carries its buttons, and its tree draws
/// what it draws pressed too (a replacement that paints only while pressed has a look; the
/// same tree not live, of which nothing is drawn at rest, makes none).
#[test]
fn a_live_cursor_s_declaration_carries_its_buttons_and_both_scenes() {
    use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiStyle};
    use koke_policy::contract::{CursorDecl, CursorLive, CursorLook};

    use super::NoLook;
    use crate::app::cursor::live::LiveButtons;

    let root = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(8.0)),
            height: Some(UiLength::Px(8.0)),
            ..UiStyle::default()
        }),
        pressed: Some(UiStyle {
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let live = CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot: Point { x: 0.0, y: 0.0 },
        scope: CursorScope::Everywhere,
        form: CursorForm::Replace,
        brightness: 0.0,
        live: Some(CursorLive { buttons: 0b1 }),
    };
    let cursor = CursorDeclaration::of(CursorId(1), &live).expect("a look");
    assert_eq!(cursor.live, Some(LiveButtons::of(0b1)));
    let Look::Tree(tree) = &cursor.look else {
        panic!("a tree's look");
    };
    assert!(tree.live_scenes().is_some());
    let resting = CursorDecl { live: None, ..live };
    assert!(matches!(
        CursorDeclaration::of(CursorId(1), &resting),
        Err(NoLook::DrawsNothing)
    ));
}
