// SPDX-License-Identifier: GPL-3.0-or-later
//! The tables of m6-plan 4.3 (the caps), 4.3a (the rules) and 4.11 (the budget of
//! declarations), row by row (K1's L0 tests).

use std::sync::Arc;

use super::check::decoration as check;
use super::limits::{self, UiCounts};
use super::patch::{Target, apply};
use super::{
    DroppedPatch, DroppedWhy, InvalidImage, InvalidUi, PatchedWindow, RebuildAnswer, ToldNotices,
    UiApplied, UiChange, UiDeclarations, UiRefusal, check_image,
};
use crate::contract::ui::{
    UiAnimation, UiAtom, UiBackdrop, UiBindTarget, UiBinding, UiCase, UiClamp, UiContent,
    UiDecoration, UiEdges, UiFill, UiFontFamily, UiGradient, UiGradientShape, UiImageFill,
    UiInputComponent, UiInsert, UiInsets, UiInsetsCase, UiInteraction, UiLength, UiMap, UiMask,
    UiMatchField, UiMatchKind, UiMatcher, UiMotion, UiMotionValue, UiNode, UiNodeId, UiOp,
    UiOrigin, UiProperty, UiPropertyAnimation, UiRadial, UiRebuildInputs, UiRole, UiRubber,
    UiSegment, UiSetInsets, UiSetMotion, UiSetStyle, UiSetText, UiShadow, UiSlotKind, UiSpring,
    UiStage, UiStateAtom, UiStateSpace, UiStop, UiStyle, UiStyleState, UiText, UiTrack, UiTrigger,
    UiVec2,
};
use crate::contract::{
    AnimationSpec, Curve, DeclarationKind, DeclarationRefusal, DeclareImage, Effect, OwnerKind,
    PolicyWindowId, Rect, RefusedDeclaration, UiDeclare, UiPatch, UiSlotId, WindowInfo,
    WindowState, World,
};

// --- Trees. ---

fn id(n: u32) -> UiNodeId {
    UiNodeId(n)
}

fn boxed(n: u32, children: Vec<UiNode>) -> UiNode {
    UiNode {
        children,
        ..UiNode::new(id(n))
    }
}

fn text(n: u32, literal: &str) -> UiNode {
    UiNode {
        content: UiContent::Text(UiText::Literal(literal.into())),
        ..UiNode::new(id(n))
    }
}

fn client(n: u32) -> UiNode {
    UiNode {
        content: UiContent::ClientArea,
        ..UiNode::new(id(n))
    }
}

/// A root (1) of a title (2) and the client area (3).
fn plain_root() -> UiNode {
    boxed(
        1,
        vec![
            UiNode {
                role: Some(UiRole::Title),
                content: UiContent::Text(UiText::WindowTitle),
                ..UiNode::new(id(2))
            },
            client(3),
        ],
    )
}

fn deco(root: UiNode) -> UiDecoration {
    UiDecoration {
        window_match: None,
        insets: Some(UiInsets {
            top: 28,
            right: 3,
            bottom: 3,
            left: 3,
        }),
        root,
        space: None,
        insets_cases: Vec::new(),
        default_package: false,
        rebuild_on: None,
    }
}

fn plain() -> UiDecoration {
    deco(plain_root())
}

/// `plain` with `node` put last under the root.
fn with(node: UiNode) -> UiDecoration {
    let mut d = plain();
    d.root.children.push(node);
    d
}

/// `plain` with node 4, of this style, under the root.
fn styled(style: UiStyle) -> UiDecoration {
    with(UiNode {
        style: Some(style),
        ..UiNode::new(id(4))
    })
}

fn invalid(d: UiDecoration) -> InvalidUi {
    check(d).expect_err("refused")
}

fn checked(d: UiDecoration) -> UiDecoration {
    check(d).expect("taken").decoration
}

/// The style of node 4 of `d` after the check.
fn style_after(style: UiStyle) -> UiStyle {
    checked(styled(style)).root.children[2]
        .style
        .clone()
        .expect("a style")
}

/// A chain of `depth` boxes from the root, the client area in the last.
fn chain(depth: usize) -> UiDecoration {
    let mut node = client(depth as u32);
    for n in (1..depth as u32).rev() {
        node = boxed(n, vec![node]);
    }
    deco(node)
}

/// `count` nodes in all: the root, the client area, and boxes.
fn wide(count: usize) -> UiDecoration {
    let mut children = vec![client(2)];
    children.extend((3..=count as u32).map(|n| UiNode::new(id(n))));
    deco(boxed(1, children))
}

// --- The caps of a tree (4.3's list). ---

#[test]
fn a_plain_decoration_is_taken_and_counted() {
    let taken = check(plain()).expect("taken");
    assert_eq!(taken.decoration, plain());
    assert_eq!(
        taken.counts,
        UiCounts {
            nodes: 3,
            ..UiCounts::default()
        }
    );
}

#[test]
fn a_slot_has_at_most_4096_nodes() {
    assert_eq!(check(wide(4096)).expect("taken").counts.nodes, 4096);
    assert_eq!(invalid(wide(4097)), InvalidUi::TooManyNodes(4097));
}

#[test]
fn a_tree_is_at_most_64_deep() {
    assert!(check(chain(64)).is_ok());
    assert_eq!(invalid(chain(65)), InvalidUi::TooDeep);
}

#[test]
fn a_text_is_at_most_4_kib_and_a_slot_s_64_kib() {
    assert!(check(with(text(4, &"a".repeat(4096)))).is_ok());
    assert_eq!(
        invalid(with(text(4, &"a".repeat(4097)))),
        InvalidUi::LiteralTooLong(4097)
    );
    let texts = |extra: usize| {
        let mut d = plain();
        d.root
            .children
            .extend((0..16).map(|n| text(10 + n, &"a".repeat(4096))));
        d.root.children.push(text(99, &"b".repeat(extra)));
        d
    };
    assert_eq!(check(texts(0)).expect("taken").counts.text, 65536);
    assert_eq!(invalid(texts(1)), InvalidUi::SlotTextTooLong(65537));
}

#[test]
fn a_decoration_has_exactly_one_client_area() {
    let none = deco(boxed(1, vec![text(2, "x")]));
    assert_eq!(invalid(none), InvalidUi::ClientAreas(0));
    assert_eq!(invalid(with(client(4))), InvalidUi::ClientAreas(2));
}

#[test]
fn the_client_area_and_its_ancestors_have_no_present() {
    let mask = Some(UiMask::of([0]));
    let mut on_client = plain();
    on_client.root.children[1].present = mask.clone();
    assert_eq!(invalid(on_client), InvalidUi::PresentOverClientArea(id(3)));
    let mut on_root = plain();
    on_root.root.present = mask.clone();
    assert_eq!(invalid(on_root), InvalidUi::PresentOverClientArea(id(1)));
    let mut on_title = plain();
    on_title.root.children[0].present = mask;
    assert!(check(on_title).is_ok());
}

#[test]
fn ids_are_unique_and_not_0() {
    assert_eq!(
        invalid(with(text(2, "again"))),
        InvalidUi::DuplicateId(id(2))
    );
    assert_eq!(invalid(with(text(0, "zero"))), InvalidUi::ZeroId);
}

#[test]
fn only_boxes_have_children() {
    let leaves = [
        UiContent::Text(UiText::Literal("t".into())),
        UiContent::ImageKey(vec![7; 32]),
        UiContent::Icon(crate::contract::ui::UiIcon::Close),
        UiContent::WindowAppIcon,
    ];
    for content in leaves {
        let leaf = UiNode {
            content,
            children: vec![UiNode::new(id(5))],
            ..UiNode::new(id(4))
        };
        assert_eq!(invalid(with(leaf)), InvalidUi::ChildrenOfLeaf(id(4)));
    }
    let mut client_with_child = plain();
    client_with_child.root.children[1].children = vec![UiNode::new(id(5))];
    assert_eq!(invalid(client_with_child), InvalidUi::ChildrenOfLeaf(id(3)));
}

#[test]
fn numbers_that_are_not_finite_refuse_and_others_are_clamped() {
    let nan = UiStyle {
        opacity: Some(f32::NAN),
        ..UiStyle::default()
    };
    assert!(matches!(invalid(styled(nan)), InvalidUi::NotFinite(_)));
    let infinite_width = UiStyle {
        width: Some(UiLength::Px(f32::INFINITY)),
        ..UiStyle::default()
    };
    assert!(matches!(
        invalid(styled(infinite_width)),
        InvalidUi::NotFinite(_)
    ));
    let margin = UiStyle {
        margin: Some(UiEdges {
            top: f32::NEG_INFINITY,
            ..UiEdges::default()
        }),
        ..UiStyle::default()
    };
    assert!(matches!(invalid(styled(margin)), InvalidUi::NotFinite(_)));

    let wild = UiStyle {
        opacity: Some(2.0),
        gap: Some(-1.0),
        width: Some(UiLength::Px(5000.0)),
        height: Some(UiLength::Fraction(1.5)),
        margin: Some(UiEdges {
            top: -3.0,
            right: 5000.0,
            bottom: 1.0,
            left: 0.0,
        }),
        grow: Some(100.0),
        shrink: Some(-1.0),
        border_width: Some(2000.0),
        corner_radius: Some(-1.0),
        font_size: Some(2.0),
        font_weight: Some(1000),
        offset: Some(UiVec2 {
            x: 300.0,
            y: -300.0,
        }),
        scale: Some(UiVec2 { x: 5.0, y: -1.0 }),
        rotation: Some(4000.0),
        origin: Some(UiOrigin { x: 2.0, y: -1.0 }),
        ..UiStyle::default()
    };
    let clamped = UiStyle {
        opacity: Some(1.0),
        gap: Some(0.0),
        width: Some(UiLength::Px(4096.0)),
        height: Some(UiLength::Fraction(1.0)),
        margin: Some(UiEdges {
            top: 0.0,
            right: 4096.0,
            bottom: 1.0,
            left: 0.0,
        }),
        grow: Some(64.0),
        shrink: Some(0.0),
        border_width: Some(1024.0),
        corner_radius: Some(0.0),
        font_size: Some(4.0),
        font_weight: Some(900),
        offset: Some(UiVec2 {
            x: 256.0,
            y: -256.0,
        }),
        scale: Some(UiVec2 { x: 4.0, y: 0.0 }),
        rotation: Some(3600.0),
        origin: Some(UiOrigin { x: 1.0, y: 0.0 }),
        ..UiStyle::default()
    };
    assert_eq!(style_after(wild), clamped);
    let small = UiStyle {
        font_size: Some(300.0),
        font_weight: Some(50),
        ..UiStyle::default()
    };
    let small = style_after(small);
    assert_eq!(
        (small.font_size, small.font_weight),
        (Some(256.0), Some(100))
    );
}

#[test]
fn hover_pressed_and_cases_are_checked_as_the_base() {
    let nan = || UiStyle {
        rotation: Some(f32::NAN),
        ..UiStyle::default()
    };
    let hover = UiNode {
        hover: Some(nan()),
        ..UiNode::new(id(4))
    };
    assert!(matches!(invalid(with(hover)), InvalidUi::NotFinite(_)));
    let pressed = UiNode {
        pressed: Some(nan()),
        ..UiNode::new(id(4))
    };
    assert!(matches!(invalid(with(pressed)), InvalidUi::NotFinite(_)));
    let case = UiNode {
        cases: vec![UiCase {
            when: UiMask::of([0]),
            style: nan(),
        }],
        ..UiNode::new(id(4))
    };
    assert!(matches!(invalid(with(case)), InvalidUi::NotFinite(_)));
}

#[test]
fn insets_and_the_edge_band_are_clamped() {
    let mut d = plain();
    d.insets = Some(UiInsets {
        top: 300,
        right: 0,
        bottom: 256,
        left: 1,
    });
    d.root.children[0].edge_band = Some(40);
    let d = checked(d);
    assert_eq!(
        d.insets,
        Some(UiInsets {
            top: 256,
            right: 0,
            bottom: 256,
            left: 1,
        })
    );
    assert_eq!(d.root.children[0].edge_band, Some(32));
}

#[test]
fn a_font_family_name_is_at_most_64_bytes() {
    let named = |n: usize| UiStyle {
        font_family: Some(UiFontFamily::Name("f".repeat(n))),
        ..UiStyle::default()
    };
    assert!(check(styled(named(64))).is_ok());
    assert_eq!(invalid(styled(named(65))), InvalidUi::FontNameTooLong(65));
}

// --- The state space (4.3's state row, 4.3a's states and masks). ---

fn state(atom: UiStateAtom) -> UiAtom {
    UiAtom::State(atom)
}

fn matcher(pattern: &str) -> UiAtom {
    UiAtom::Matcher(UiMatcher {
        field: UiMatchField::AppId,
        kind: UiMatchKind::Glob,
        pattern: pattern.into(),
    })
}

fn spaced(atoms: Vec<UiAtom>) -> UiDecoration {
    let mut d = plain();
    d.space = Some(UiStateSpace { atoms });
    d
}

const ATOMS: [UiStateAtom; 13] = [
    UiStateAtom::Hovered,
    UiStateAtom::Pressed,
    UiStateAtom::Focused,
    UiStateAtom::Maximized,
    UiStateAtom::Fullscreen,
    UiStateAtom::SnappedLeft,
    UiStateAtom::SnappedRight,
    UiStateAtom::SnappedTop,
    UiStateAtom::SnappedBottom,
    UiStateAtom::Moving,
    UiStateAtom::Resizing,
    UiStateAtom::Urgent,
    UiStateAtom::Xwayland,
];

#[test]
fn a_space_has_at_most_8_atoms_each_once() {
    assert!(check(spaced(ATOMS[..8].iter().copied().map(state).collect())).is_ok());
    assert_eq!(
        invalid(spaced(ATOMS[..9].iter().copied().map(state).collect())),
        InvalidUi::TooManyAtoms(9)
    );
    assert_eq!(
        invalid(spaced(vec![
            state(UiStateAtom::Focused),
            state(UiStateAtom::Focused)
        ])),
        InvalidUi::DuplicateAtom
    );
    assert_eq!(
        invalid(spaced(vec![matcher("foot*"), matcher("foot*")])),
        InvalidUi::DuplicateAtom
    );
    let mut both = spaced(vec![state(UiStateAtom::Focused)]);
    both.rebuild_on = Some(UiRebuildInputs {
        atoms: vec![state(UiStateAtom::Focused)],
        ..UiRebuildInputs::default()
    });
    assert_eq!(invalid(both), InvalidUi::DuplicateAtom);
}

/// Judgment-log 144.4 (m8-stage5-freeze 1.3, 1.5): the captured state (version 5) may be in the
/// space and never among the rebuild atoms: kokeWM never tells the host which window is shared
/// (`CapturedRebuilt`, the wire's INVALID).
#[test]
fn the_captured_state_is_never_a_rebuild_input() {
    assert!(
        check(spaced(vec![
            state(UiStateAtom::Focused),
            state(UiStateAtom::Captured)
        ]))
        .is_ok()
    );
    let mut rebuilt = spaced(vec![state(UiStateAtom::Focused)]);
    rebuilt.rebuild_on = Some(UiRebuildInputs {
        atoms: vec![state(UiStateAtom::Hovered), state(UiStateAtom::Captured)],
        title: true,
        app_id: false,
    });
    assert_eq!(invalid(rebuilt), InvalidUi::CapturedRebuilt);
    assert_eq!(
        InvalidUi::CapturedRebuilt.to_string(),
        "the captured state is never a rebuild input"
    );
}

#[test]
fn an_insets_case_on_a_stage_5_atom_is_refused() {
    for atom in [UiStateAtom::Captured, UiStateAtom::HasIcon] {
        let mut d = spaced(vec![state(UiStateAtom::Maximized), state(atom)]);
        d.insets_cases = vec![UiInsetsCase {
            when: UiMask::of([2, 3]),
            insets: UiInsets::default(),
        }];
        assert_eq!(invalid(d), InvalidUi::InsetsOnOtherAtoms);
    }
}

#[test]
fn at_most_8_atoms_ask_for_a_rebuild() {
    let rebuild = |n: usize| {
        let mut d = plain();
        d.rebuild_on = Some(UiRebuildInputs {
            atoms: ATOMS[..n].iter().copied().map(state).collect(),
            title: true,
            app_id: false,
        });
        d
    };
    assert!(check(rebuild(8)).is_ok());
    assert_eq!(invalid(rebuild(9)), InvalidUi::TooManyRebuildAtoms(9));
}

#[test]
fn a_matcher_s_pattern_is_at_most_256_bytes() {
    assert!(check(spaced(vec![matcher(&"*".repeat(256))])).is_ok());
    assert_eq!(
        invalid(spaced(vec![matcher(&"*".repeat(257))])),
        InvalidUi::PatternTooLong(257)
    );
}

#[test]
fn a_mask_is_32_bytes_within_the_space() {
    let present = |mask: UiMask| {
        let mut d = spaced(vec![
            state(UiStateAtom::Focused),
            state(UiStateAtom::Maximized),
        ]);
        d.root.children[0].present = Some(mask);
        d
    };
    assert!(check(present(UiMask::of([0, 3]))).is_ok());
    assert_eq!(
        invalid(present(UiMask { bits: vec![0; 31] })),
        InvalidUi::MaskLength(31)
    );
    assert_eq!(
        invalid(present(UiMask { bits: vec![0; 33] })),
        InvalidUi::MaskLength(33)
    );
    assert_eq!(
        invalid(present(UiMask::of([4]))),
        InvalidUi::MaskPastSpace(4)
    );
    let mut no_space = plain();
    no_space.root.children[0].present = Some(UiMask::of([1]));
    assert_eq!(invalid(no_space), InvalidUi::MaskPastSpace(1));
}

#[test]
fn a_node_has_at_most_16_cases() {
    let cased = |n: usize| {
        with(UiNode {
            cases: (0..n)
                .map(|_| UiCase {
                    when: UiMask::of([0]),
                    style: UiStyle::default(),
                })
                .collect(),
            ..UiNode::new(id(4))
        })
    };
    assert_eq!(check(cased(16)).expect("taken").counts.cases, 16);
    assert_eq!(invalid(cased(17)), InvalidUi::TooManyCases(17));
}

#[test]
fn insets_cases_are_at_most_16_on_window_states_only() {
    let cases = |atoms: Vec<UiAtom>, when: UiMask, n: usize| {
        let mut d = spaced(atoms);
        d.insets_cases = (0..n)
            .map(|_| UiInsetsCase {
                when: when.clone(),
                insets: UiInsets::default(),
            })
            .collect();
        d
    };
    let maximized = vec![state(UiStateAtom::Focused), state(UiStateAtom::Maximized)];
    // Combinations 2 and 3: maximized, focused or not.
    assert!(check(cases(maximized.clone(), UiMask::of([2, 3]), 16)).is_ok());
    assert_eq!(
        invalid(cases(maximized.clone(), UiMask::of([2, 3]), 17)),
        InvalidUi::TooManyInsetsCases(17)
    );
    // Combination 3 alone: maximized and focused, so it depends on the focus.
    assert_eq!(
        invalid(cases(maximized, UiMask::of([3]), 1)),
        InvalidUi::InsetsOnOtherAtoms
    );
    assert_eq!(
        invalid(cases(vec![matcher("foot")], UiMask::of([1]), 1)),
        InvalidUi::InsetsOnOtherAtoms
    );
    let window_states = vec![
        state(UiStateAtom::Maximized),
        state(UiStateAtom::Fullscreen),
        state(UiStateAtom::SnappedLeft),
        state(UiStateAtom::SnappedRight),
        state(UiStateAtom::SnappedTop),
        state(UiStateAtom::SnappedBottom),
    ];
    assert!(check(cases(window_states, UiMask::of([1, 5, 63]), 1)).is_ok());
}

// --- Motion (4.3's motion row and limits). ---

fn segment(value: UiMotionValue, delay_ms: u32, duration_ms: u32) -> UiSegment {
    UiSegment {
        delay_ms,
        duration_ms,
        value,
        curve: None,
    }
}

fn opacity(value: f32) -> UiMotionValue {
    UiMotionValue::Opacity(value)
}

fn track(trigger: UiTrigger, segments: Vec<UiSegment>, repeat: Option<u32>) -> UiTrack {
    UiTrack {
        trigger,
        segments,
        repeat,
    }
}

fn moving(tracks: Vec<UiTrack>) -> UiDecoration {
    with(UiNode {
        motion: Some(UiMotion { tracks }),
        ..UiNode::new(id(4))
    })
}

fn motion_after(tracks: Vec<UiTrack>) -> Vec<UiTrack> {
    checked(moving(tracks)).root.children[2]
        .motion
        .clone()
        .expect("a motion")
        .tracks
}

#[test]
fn an_endless_loop_refuses_and_repeats_are_clamped() {
    let once = |repeat| {
        track(
            UiTrigger::Appear,
            vec![segment(opacity(1.0), 0, 100)],
            repeat,
        )
    };
    assert_eq!(invalid(moving(vec![once(Some(0))])), InvalidUi::EndlessLoop);
    assert_eq!(motion_after(vec![once(None)])[0].repeat, None);
    assert_eq!(motion_after(vec![once(Some(20))])[0].repeat, Some(16));
}

#[test]
fn a_track_moves_one_property() {
    let mixed = track(
        UiTrigger::Appear,
        vec![
            segment(opacity(0.5), 0, 100),
            segment(UiMotionValue::Rotation(10.0), 0, 100),
        ],
        None,
    );
    assert_eq!(invalid(moving(vec![mixed])), InvalidUi::MixedTrack);
}

#[test]
fn two_tracks_of_one_trigger_move_different_properties() {
    let fade = |trigger| track(trigger, vec![segment(opacity(0.5), 0, 100)], None);
    let spin = track(
        UiTrigger::Appear,
        vec![segment(UiMotionValue::Rotation(10.0), 0, 100)],
        None,
    );
    assert_eq!(
        invalid(moving(vec![
            fade(UiTrigger::Appear),
            fade(UiTrigger::Appear)
        ])),
        InvalidUi::SameTriggerTwice
    );
    assert!(check(moving(vec![fade(UiTrigger::Appear), spin])).is_ok());
    assert!(
        check(moving(vec![
            fade(UiTrigger::Appear),
            fade(UiTrigger::HoverEnter)
        ]))
        .is_ok()
    );
}

#[test]
fn a_track_has_1_to_32_segments() {
    let of = |n: usize| {
        track(
            UiTrigger::Click,
            (0..n).map(|_| segment(opacity(1.0), 0, 10)).collect(),
            None,
        )
    };
    assert!(check(moving(vec![of(32)])).is_ok());
    assert_eq!(invalid(moving(vec![of(33)])), InvalidUi::Segments(33));
    assert_eq!(invalid(moving(vec![of(0)])), InvalidUi::Segments(0));
}

#[test]
fn a_track_plays_at_most_30000_ms_in_all() {
    // 3 segments of 5000 ms after 0 ms, twice: 30,000 ms.
    let long = |last_delay| {
        track(
            UiTrigger::Appear,
            vec![
                segment(opacity(0.0), 0, 5000),
                segment(opacity(1.0), 0, 5000),
                segment(opacity(0.0), last_delay, 5000),
            ],
            Some(2),
        )
    };
    assert!(check(moving(vec![long(0)])).is_ok());
    let past = track(
        UiTrigger::Appear,
        vec![
            segment(opacity(0.0), 1, 5000),
            segment(opacity(1.0), 0, 5000),
            segment(opacity(0.0), 0, 5000),
        ],
        Some(2),
    );
    assert_eq!(invalid(moving(vec![past])), InvalidUi::TrackTooLong(30_002));
}

#[test]
fn segments_and_values_are_clamped_and_nan_refuses() {
    let wild = track(
        UiTrigger::Appear,
        vec![segment(opacity(2.0), 6000, 9000)],
        None,
    );
    let after = &motion_after(vec![wild])[0].segments[0];
    assert_eq!(*after, segment(opacity(1.0), 5000, 5000));
    let values = [
        (
            UiMotionValue::Offset(UiVec2 {
                x: 300.0,
                y: -300.0,
            }),
            UiMotionValue::Offset(UiVec2 {
                x: 256.0,
                y: -256.0,
            }),
        ),
        (
            UiMotionValue::Scale(UiVec2 { x: 5.0, y: -1.0 }),
            UiMotionValue::Scale(UiVec2 { x: 4.0, y: 0.0 }),
        ),
        (
            UiMotionValue::Rotation(-4000.0),
            UiMotionValue::Rotation(-3600.0),
        ),
        (
            UiMotionValue::Tint(0x1234_5678),
            UiMotionValue::Tint(0x1234_5678),
        ),
    ];
    for (value, want) in values {
        let one = track(UiTrigger::Appear, vec![segment(value, 0, 10)], None);
        assert_eq!(motion_after(vec![one])[0].segments[0].value, want);
    }
    let nan = track(
        UiTrigger::Appear,
        vec![segment(opacity(f32::NAN), 0, 10)],
        None,
    );
    assert!(matches!(
        invalid(moving(vec![nan])),
        InvalidUi::NotFinite(_)
    ));
}

/// judgment-log J-8975: an elastic easing's table goes past 1, and the check keeps it so.
#[test]
fn a_segment_s_table_past_one_keeps_its_values() {
    let table = Some(Curve::Lut(vec![0.0, 1.5, 1.0]));
    let release = track(
        UiTrigger::Release,
        vec![UiSegment {
            curve: table.clone(),
            ..segment(UiMotionValue::Scale(UiVec2 { x: 1.0, y: 1.0 }), 0, 500)
        }],
        None,
    );
    assert_eq!(motion_after(vec![release])[0].segments[0].curve, table);
}

#[test]
fn a_node_has_at_most_16_tracks_and_a_slot_4096() {
    let tracks = |n: usize| {
        (0..n)
            .map(|_| track(UiTrigger::Click, vec![segment(opacity(1.0), 0, 1)], None))
            .collect::<Vec<_>>()
    };
    assert_eq!(invalid(moving(tracks(17))), InvalidUi::TooManyTracks(17));
    // Tracks of one trigger move one property: different triggers for 16 tracks.
    let sixteen = || {
        let triggers = [
            UiTrigger::Appear,
            UiTrigger::HoverEnter,
            UiTrigger::HoverLeave,
            UiTrigger::Press,
            UiTrigger::Release,
            UiTrigger::FocusGain,
            UiTrigger::FocusLoss,
            UiTrigger::Click,
        ];
        triggers
            .iter()
            .flat_map(|&t| {
                [
                    track(t, vec![segment(opacity(1.0), 0, 1)], None),
                    track(t, vec![segment(UiMotionValue::Rotation(1.0), 0, 1)], None),
                ]
            })
            .collect::<Vec<_>>()
    };
    let slot = |nodes: u32, extra: usize| {
        let mut d = plain();
        d.root.children.extend((0..nodes).map(|n| UiNode {
            motion: Some(UiMotion { tracks: sixteen() }),
            ..UiNode::new(id(10 + n))
        }));
        d.root.children.push(UiNode {
            motion: Some(UiMotion {
                tracks: tracks(extra),
            }),
            ..UiNode::new(id(9))
        });
        d
    };
    let full = check(slot(256, 0)).expect("taken");
    assert_eq!((full.counts.tracks, full.counts.segments), (4096, 4096));
    assert_eq!(invalid(slot(256, 1)), InvalidUi::SlotTracks(4097));
}

// --- Implicit animations (4.3's animation row). ---

fn animated(animation: UiAnimation, animations: Vec<UiPropertyAnimation>) -> UiDecoration {
    with(UiNode {
        animation: Some(animation),
        animations,
        ..UiNode::new(id(4))
    })
}

#[test]
fn springs_and_timed_animations_are_clamped() {
    let spring = |response, damping_fraction| {
        UiAnimation::Spring(UiSpring {
            response,
            damping_fraction,
        })
    };
    let after = |a: UiAnimation| {
        checked(animated(a, Vec::new())).root.children[2]
            .animation
            .clone()
            .expect("an animation")
    };
    assert_eq!(after(spring(0.01, 0.05)), spring(0.05, 0.1));
    assert_eq!(after(spring(10.0, 3.0)), spring(5.0, 2.0));
    assert!(matches!(
        invalid(animated(spring(f32::NAN, 1.0), Vec::new())),
        InvalidUi::NotFinite(_)
    ));
    let timed = |duration_ms, curve| {
        UiAnimation::Timed(AnimationSpec {
            effect: Effect::Unspecified,
            duration_ms,
            curve,
            params: None,
            user_effect: None,
        })
    };
    assert_eq!(after(timed(9000, None)), timed(5000, None));
    assert!(matches!(
        invalid(animated(
            timed(100, Some(Curve::Lut(vec![0.5]))),
            Vec::new()
        )),
        InvalidUi::BadCurve(_)
    ));
    assert_eq!(after(UiAnimation::None), UiAnimation::None);
}

#[test]
fn one_animation_a_property() {
    let of = |property| UiPropertyAnimation {
        property,
        animation: UiAnimation::None,
    };
    assert!(
        check(animated(
            UiAnimation::None,
            vec![of(UiProperty::Fill), of(UiProperty::Layout)]
        ))
        .is_ok()
    );
    assert_eq!(
        invalid(animated(
            UiAnimation::None,
            vec![of(UiProperty::Fill), of(UiProperty::Fill)]
        )),
        InvalidUi::AnimationTwice(UiProperty::Fill)
    );
}

// --- Bindings (4.3's binding row). ---

fn binding(target: UiBindTarget, stages: Vec<UiStage>) -> UiBinding {
    UiBinding {
        target,
        source: UiInteraction::Pointer,
        component: UiInputComponent::X,
        stages,
        mix_to: 0,
        chase: None,
        spin_back: None,
        spin_back_ms_per_degree: 0.0,
    }
}

fn bound(bindings: Vec<UiBinding>) -> UiDecoration {
    with(UiNode {
        bindings,
        ..UiNode::new(id(4))
    })
}

const TARGETS: [UiBindTarget; 5] = [
    UiBindTarget::OffsetX,
    UiBindTarget::OffsetY,
    UiBindTarget::Rotation,
    UiBindTarget::Opacity,
    UiBindTarget::Scale,
];

#[test]
fn a_node_has_at_most_4_bindings_of_4_stages_each_target_once() {
    let map = UiStage::Map(UiMap {
        in0: -1.0,
        in1: 1.0,
        out0: -4.0,
        out1: 4.0,
    });
    assert_eq!(
        check(bound(
            TARGETS[..4]
                .iter()
                .map(|&t| binding(t, vec![map; 4]))
                .collect()
        ))
        .expect("taken")
        .counts
        .bindings,
        4
    );
    assert_eq!(
        invalid(bound(
            TARGETS.iter().map(|&t| binding(t, Vec::new())).collect()
        )),
        InvalidUi::TooManyBindings(5)
    );
    assert_eq!(
        invalid(bound(vec![binding(UiBindTarget::OffsetX, vec![map; 5])])),
        InvalidUi::TooManyStages(5)
    );
    assert_eq!(
        invalid(bound(vec![
            binding(UiBindTarget::OffsetX, Vec::new()),
            binding(UiBindTarget::OffsetX, Vec::new())
        ])),
        InvalidUi::TargetTwice(UiBindTarget::OffsetX)
    );
}

#[test]
fn stages_that_cannot_map_refuse() {
    let one = |stage| invalid(bound(vec![binding(UiBindTarget::Opacity, vec![stage])]));
    assert_eq!(
        one(UiStage::Map(UiMap {
            in0: 1.0,
            in1: 1.0,
            out0: 0.0,
            out1: 1.0,
        })),
        InvalidUi::MapOfNothing
    );
    assert_eq!(
        one(UiStage::Clamp(UiClamp { min: 2.0, max: 1.0 })),
        InvalidUi::ClampOutOfOrder
    );
    assert_eq!(
        one(UiStage::Rubber(UiRubber {
            min: 0.0,
            max: 1.0,
            range: 0.0,
        })),
        InvalidUi::BadRubber
    );
    assert_eq!(
        one(UiStage::Rubber(UiRubber {
            min: 2.0,
            max: 1.0,
            range: 5.0,
        })),
        InvalidUi::BadRubber
    );
    assert!(matches!(
        one(UiStage::Clamp(UiClamp {
            min: f32::NAN,
            max: 1.0,
        })),
        InvalidUi::NotFinite(_)
    ));
}

#[test]
fn a_slot_has_at_most_256_bindings() {
    let slot = |nodes: u32| {
        let mut d = plain();
        d.root.children.extend((0..nodes).map(|n| {
            UiNode {
                bindings: TARGETS[..4]
                    .iter()
                    .map(|&t| binding(t, Vec::new()))
                    .collect(),
                ..UiNode::new(id(10 + n))
            }
        }));
        d
    };
    assert_eq!(check(slot(64)).expect("taken").counts.bindings, 256);
    assert_eq!(invalid(slot(65)), InvalidUi::SlotBindings(260));
}

// --- Aero paint (4.3's Aero row). ---

fn stop(offset: f32) -> UiStop {
    UiStop {
        offset,
        color: 0xFFFF_FFFF,
    }
}

fn gradient(shape: Option<UiGradientShape>, stops: Vec<UiStop>) -> UiStyle {
    UiStyle {
        fill: Some(UiFill::Gradient(UiGradient { shape, stops })),
        ..UiStyle::default()
    }
}

#[test]
fn a_gradient_has_2_to_8_stops_ascending() {
    let stops = |n: usize| (0..n).map(|i| stop(i as f32 / 8.0)).collect::<Vec<_>>();
    assert!(check(styled(gradient(None, stops(2)))).is_ok());
    assert!(check(styled(gradient(None, stops(8)))).is_ok());
    assert_eq!(
        invalid(styled(gradient(None, stops(1)))),
        InvalidUi::Stops(1)
    );
    assert_eq!(
        invalid(styled(gradient(None, stops(9)))),
        InvalidUi::Stops(9)
    );
    assert_eq!(
        invalid(styled(gradient(None, vec![stop(0.5), stop(0.2)]))),
        InvalidUi::StopsOutOfOrder
    );
    let clamped = style_after(gradient(
        Some(UiGradientShape::Radial(UiRadial {
            center: Some(UiOrigin { x: 2.0, y: 0.5 }),
            radius: 9.0,
        })),
        vec![stop(-1.0), stop(0.5), stop(0.5), stop(3.0)],
    ));
    assert_eq!(
        clamped,
        gradient(
            Some(UiGradientShape::Radial(UiRadial {
                center: Some(UiOrigin { x: 1.0, y: 0.5 }),
                radius: 4.0,
            })),
            vec![stop(0.0), stop(0.5), stop(0.5), stop(1.0)],
        )
    );
}

fn shadow(radius: f32) -> UiShadow {
    UiShadow {
        color: 0x0000_0080,
        radius,
        offset_x: 0.0,
        offset_y: 2.0,
        spread: 0.0,
        blend: None,
    }
}

#[test]
fn at_most_4_shadows_and_none_is_none() {
    let shadows = |items: Vec<UiShadow>| UiStyle {
        shadows: Some(items),
        ..UiStyle::default()
    };
    assert_eq!(style_after(shadows(Vec::new())), shadows(Vec::new()));
    assert!(check(styled(shadows(vec![shadow(1.0); 4]))).is_ok());
    assert_eq!(
        invalid(styled(shadows(vec![shadow(1.0); 5]))),
        InvalidUi::TooManyShadows(5)
    );
    let wild = UiShadow {
        radius: 300.0,
        offset_x: -300.0,
        offset_y: 300.0,
        spread: -1.0,
        ..shadow(0.0)
    };
    let tame = UiShadow {
        radius: 256.0,
        offset_x: -256.0,
        offset_y: 256.0,
        spread: 0.0,
        ..shadow(0.0)
    };
    assert_eq!(style_after(shadows(vec![wild])), shadows(vec![tame]));
}

fn backdrop(blur_radius: f32) -> UiStyle {
    UiStyle {
        backdrop: Some(UiBackdrop {
            blur_radius,
            saturation: Some(3.0),
            tint: 0xFFFF_FF40,
            under_client: Some(false),
        }),
        ..UiStyle::default()
    }
}

#[test]
fn a_backdrop_is_clamped_and_a_window_has_at_most_4() {
    assert_eq!(
        style_after(backdrop(100.0)).backdrop,
        Some(UiBackdrop {
            blur_radius: 64.0,
            saturation: Some(2.0),
            tint: 0xFFFF_FF40,
            under_client: Some(false),
        })
    );
    let blurred = |n: u32| {
        let mut d = plain();
        d.root.children.extend((0..n).map(|i| UiNode {
            style: Some(backdrop(8.0)),
            ..UiNode::new(id(10 + i))
        }));
        d
    };
    assert_eq!(check(blurred(4)).expect("taken").counts.aero_nodes, 4);
    assert_eq!(invalid(blurred(5)), InvalidUi::BackdropNodes(5));
}

#[test]
fn an_image_fill_is_clamped_and_its_key_named() {
    let fill = UiStyle {
        fill: Some(UiFill::Image(UiImageFill {
            image_key: vec![1; 32],
            anchor: None,
            fit: None,
            opacity: Some(4.0),
        })),
        ..UiStyle::default()
    };
    let mut d = styled(fill);
    d.root.children.push(UiNode {
        content: UiContent::ImageKey(vec![2; 32]),
        ..UiNode::new(id(5))
    });
    let taken = check(d).expect("taken");
    let UiFill::Image(image) = taken.decoration.root.children[2]
        .style
        .as_ref()
        .and_then(|s| s.fill.clone())
        .expect("a fill")
    else {
        panic!("an image fill");
    };
    assert_eq!(image.opacity, Some(1.0));
    let mut keys = taken.images;
    keys.sort();
    assert_eq!(keys, [vec![1; 32], vec![2; 32]]);
    assert_eq!(taken.counts.aero_nodes, 1);
}

fn shader_filled(key: usize, params: usize) -> UiDecoration {
    styled(UiStyle {
        fill: Some(UiFill::Shader(crate::contract::ui::UiShaderFill {
            key: vec![4; key],
            params: vec![0.25; params],
            animated: true,
        })),
        ..UiStyle::default()
    })
}

/// m7-stage4-freeze 1.5: a node filled by a shader names a 32-byte key and at most 16 params.
#[test]
fn a_shader_fill_is_taken_within_its_caps() {
    let taken = check(shader_filled(32, 16)).expect("taken");
    assert_eq!(taken.counts.aero_nodes, 1);
    assert_eq!(
        invalid(shader_filled(31, 0)),
        InvalidUi::ShaderKeyLength(31)
    );
    assert_eq!(invalid(shader_filled(32, 17)), InvalidUi::ShaderParams(17));
    let mut nan = shader_filled(32, 1);
    if let Some(UiFill::Shader(fill)) = nan.root.children[2]
        .style
        .as_mut()
        .and_then(|s| s.fill.as_mut())
    {
        fill.params[0] = f32::INFINITY;
    }
    assert!(matches!(invalid(nan), InvalidUi::NotFinite(_)));
}

/// m7-stage4-freeze 2: a UI declaration or patch that fills a node by a shader is of version 4
/// (a session of version 3 refuses it whole); one without stays of version 3.
#[test]
fn a_shader_fill_makes_a_ui_command_of_version_4() {
    let declare = |d: UiDecoration| UiDeclare {
        slot: UiSlotId(1),
        kind: Some(UiSlotKind::Decoration(d)),
        revision: 1,
    };
    assert_eq!(declare(plain()).version(), 3);
    assert_eq!(declare(shader_filled(32, 0)).version(), 4);
    let shaded = shader_filled(32, 0).root.children[2].clone();
    let patch = |ops| UiPatch {
        slot: UiSlotId(1),
        ops,
        window: None,
        revision: 1,
        rebuild_id: None,
    };
    assert_eq!(patch(vec![UiOp::Remove(id(2))]).version(), 3);
    assert_eq!(patch(vec![UiOp::Replace(shaded.clone())]).version(), 4);
    assert_eq!(
        patch(vec![UiOp::SetStyle(UiSetStyle {
            id: id(2),
            state: UiStyleState::Hover,
            style: shaded.style.clone(),
        })])
        .version(),
        4
    );
    assert_eq!(
        patch(vec![UiOp::Insert(UiInsert {
            parent: id(1),
            index: 0,
            node: boxed(9, vec![shaded]),
        })])
        .version(),
        4
    );
}

/// m7-stage4-freeze 1.6, 2: a cursor's tree is a UI tree of version 3's types too, so a shader
/// fill in it makes the `DeclareCursor` version 4's (a session of version 3 refuses it whole).
#[test]
fn a_shader_fill_makes_a_cursor_of_version_4() {
    use crate::contract::{
        Command, CursorDecl, CursorForm, CursorId, CursorLook, CursorScope, DeclareCursor, Point,
    };
    let cursor = |look| {
        Command::DeclareCursor(Box::new(DeclareCursor {
            id: CursorId(1),
            cursor: Some(CursorDecl {
                look,
                hotspot: Point { x: 0.0, y: 0.0 },
                scope: CursorScope::Everywhere,
                form: CursorForm::Replace,
                brightness: 0.0,
                live: None,
            }),
        }))
    };
    let shaded = shader_filled(32, 0).root.children[2].clone();
    assert_eq!(cursor(CursorLook::Image(vec![1; 32])).version(), 3);
    assert_eq!(
        cursor(CursorLook::Tree(Box::new(boxed(1, vec![text(2, "x")])))).version(),
        3
    );
    assert_eq!(
        cursor(CursorLook::Tree(Box::new(boxed(1, vec![shaded])))).version(),
        4
    );
    let forget = Command::DeclareCursor(Box::new(DeclareCursor {
        id: CursorId(1),
        cursor: None,
    }));
    assert_eq!(forget.version(), 3);
}

// --- Version 5 (m8-stage5-freeze 1.2, 1.3, 1.5, 1.6). ---

fn text_shadow(radius: f32, offset: f32, spread: f32) -> crate::contract::ui::UiTextShadow {
    crate::contract::ui::UiTextShadow {
        color: 0x0000_0066,
        radius,
        offset_x: offset,
        offset_y: -offset,
        spread,
        blend: None,
    }
}

fn text_shadowed(items: Vec<crate::contract::ui::UiTextShadow>) -> UiDecoration {
    styled(UiStyle {
        text_shadows: Some(items),
        ..UiStyle::default()
    })
}

fn angle(target: UiBindTarget, source: UiInteraction, stages: Vec<UiStage>) -> UiBinding {
    UiBinding {
        target,
        source,
        component: UiInputComponent::Angle,
        stages,
        mix_to: 0,
        chase: None,
        spin_back: None,
        spin_back_ms_per_degree: 0.0,
    }
}

/// m8-stage5-freeze 1.2, 1.6: at most 4 text shadows (a fifth refuses the decoration), the
/// radius clamped to 0..=64 (P0-T's 64, J-8463, J-8522; 32 kept), the spread to 0..=16 and
/// the offsets to ±64; NaN and infinities refuse it. Present and empty is no text shadow, and
/// kept so.
#[test]
fn text_shadows_are_taken_within_their_caps_and_clamped() {
    let style = style_after(UiStyle {
        text_shadows: Some(vec![
            text_shadow(64.5, 64.5, 16.5),
            text_shadow(-1.0, -64.5, -0.5),
            text_shadow(64.0, 64.0, 16.0),
            text_shadow(32.5, 1.0, 0.0),
        ]),
        ..UiStyle::default()
    });
    assert_eq!(
        style.text_shadows,
        Some(vec![
            text_shadow(64.0, 64.0, 16.0),
            text_shadow(0.0, -64.0, 0.0),
            text_shadow(64.0, 64.0, 16.0),
            text_shadow(32.5, 1.0, 0.0),
        ])
    );
    assert_eq!(limits::MAX_TEXT_SHADOWS, 4);
    assert_eq!(limits::MAX_TEXT_SHADOW_RADIUS, 64.0);
    assert_eq!(
        invalid(text_shadowed(vec![text_shadow(1.0, 0.0, 0.0); 5])),
        InvalidUi::TooManyTextShadows(5)
    );
    let empty = style_after(UiStyle {
        text_shadows: Some(Vec::new()),
        ..UiStyle::default()
    });
    assert_eq!(empty.text_shadows, Some(Vec::new()));
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for field in 0..4 {
            let mut shadow = text_shadow(1.0, 0.0, 0.0);
            match field {
                0 => shadow.radius = bad,
                1 => shadow.offset_x = bad,
                2 => shadow.offset_y = bad,
                _ => shadow.spread = bad,
            }
            assert!(
                matches!(
                    invalid(text_shadowed(vec![shadow])),
                    InvalidUi::NotFinite(_)
                ),
                "{bad} in field {field}"
            );
        }
    }
    // The same in a patch's style, which goes through the same checks.
    let refused = ops_on(
        &plain(),
        vec![UiOp::SetStyle(UiSetStyle {
            id: id(2),
            state: UiStyleState::Hover,
            style: Some(UiStyle {
                text_shadows: Some(vec![text_shadow(1.0, 0.0, 0.0); 5]),
                ..UiStyle::default()
            }),
        })],
    );
    assert_eq!(refused, Err(InvalidUi::TooManyTextShadows(5)));
}

/// m8-stage5-freeze 1.3: the text shadows' animation and mix are a decoration's (taken), the
/// angle is a live cursor's tree's alone: a decoration's binding of it is refused, in a
/// declaration and in a patch.
#[test]
fn an_angle_is_refused_outside_a_live_cursor_s_tree() {
    let carried = checked(with(UiNode {
        animations: vec![UiPropertyAnimation {
            property: UiProperty::TextShadows,
            animation: UiAnimation::None,
        }],
        bindings: vec![UiBinding {
            target: UiBindTarget::TextShadowMix,
            source: UiInteraction::Pointer,
            component: UiInputComponent::X,
            stages: Vec::new(),
            mix_to: 0xffff_ffff,
            chase: None,
            spin_back: None,
            spin_back_ms_per_degree: 0.0,
        }],
        ..UiNode::new(id(4))
    }));
    assert_eq!(carried.root.children[2].animations.len(), 1);
    assert_eq!(carried.root.children[2].bindings.len(), 1);
    for source in [UiInteraction::Pointer, UiInteraction::Press] {
        let node = UiNode {
            bindings: vec![angle(UiBindTarget::Rotation, source, Vec::new())],
            ..UiNode::new(id(4))
        };
        assert_eq!(
            invalid(with(node.clone())),
            InvalidUi::Angle("outside a live cursor's tree"),
            "{source:?}"
        );
        assert_eq!(
            ops_on(
                &plain(),
                vec![UiOp::Insert(UiInsert {
                    parent: id(1),
                    index: 0,
                    node,
                })]
            ),
            Err(InvalidUi::Angle("outside a live cursor's tree"))
        );
    }
}

/// `binding` with a chase, a spin back and milliseconds per degree, as `parts` gives them:
/// a chase, a spin back, both, or milliseconds per degree alone.
fn turning_parts(binding: UiBinding, parts: u8) -> UiBinding {
    let timed = AnimationSpec {
        effect: Effect::Unspecified,
        duration_ms: 200,
        curve: None,
        params: None,
        user_effect: None,
    };
    let chase = Some(UiAnimation::Spring(UiSpring {
        response: 0.3,
        damping_fraction: 1.0,
    }));
    match parts {
        0 => UiBinding { chase, ..binding },
        1 => UiBinding {
            spin_back: Some(timed),
            ..binding
        },
        2 => UiBinding {
            chase,
            spin_back: Some(timed),
            spin_back_ms_per_degree: 0.5,
            ..binding
        },
        _ => UiBinding {
            spin_back_ms_per_degree: 0.5,
            ..binding
        },
    }
}

/// m8-stage5-freeze 1.5 (judgment-log 132.2): a decoration's binding with a chase, a spin back
/// or milliseconds per degree is refused (`Turning`; an ANGLE one by the angle's rule first),
/// in a declaration and in a patch's subtree alike.
#[test]
fn a_decoration_s_binding_has_no_chase_or_spin_back() {
    let off = InvalidUi::Turning("a chase or a spin back but no angle");
    let without = InvalidUi::Turning("milliseconds per degree but no spin back");
    let outside = InvalidUi::Angle("outside a live cursor's tree");
    let x = binding(UiBindTarget::OffsetX, Vec::new());
    let cases = [
        (turning_parts(x.clone(), 0), off.clone()),
        (turning_parts(x.clone(), 1), off.clone()),
        (turning_parts(x.clone(), 2), off),
        (turning_parts(x, 3), without),
        (
            turning_parts(
                angle(UiBindTarget::Rotation, UiInteraction::Press, Vec::new()),
                2,
            ),
            outside,
        ),
    ];
    for (b, why) in cases {
        let node = UiNode {
            bindings: vec![b.clone()],
            ..UiNode::new(id(4))
        };
        assert_eq!(invalid(with(node.clone())), why, "{b:?}");
        assert_eq!(
            ops_on(
                &plain(),
                vec![UiOp::Insert(UiInsert {
                    parent: id(1),
                    index: 0,
                    node: boxed(9, vec![node]),
                })]
            ),
            Err(why),
            "{b:?}"
        );
    }
    assert_eq!(
        InvalidUi::Turning("a chase or a spin back but no angle").to_string(),
        "a binding with a chase or a spin back but no angle"
    );
}

/// m8-stage5-freeze 1.5 (judgment-log 132.2): a binding with a chase, a spin back or
/// milliseconds per degree (NaN ones too) is of version 5, so a session of version 4 refuses
/// its command whole (`NotInVersion`) before any check of its parts: a UI declaration, a patch
/// and a cursor at rest (a live cursor is of version 5 by its `live` already). Present is on the
/// wire: a chase of none and negative milliseconds per degree too; -0 is 0, of version 3
/// (judgment-log 132.6's J-9093, the C# gate alike).
#[test]
fn a_binding_with_a_chase_or_spin_back_needs_version_5() {
    use crate::check::{self, Rejected};
    use crate::contract::{
        Command, CursorDecl, CursorForm, CursorId, CursorLook, CursorScope, DeclareCursor, Point,
    };
    let press_x = UiBinding {
        source: UiInteraction::Press,
        ..binding(UiBindTarget::OffsetX, Vec::new())
    };
    let nan = UiBinding {
        spin_back_ms_per_degree: f32::NAN,
        ..press_x.clone()
    };
    let chase_of_none = UiBinding {
        chase: Some(UiAnimation::None),
        ..press_x.clone()
    };
    let negative = UiBinding {
        spin_back_ms_per_degree: -0.5,
        ..press_x.clone()
    };
    let bound = |b: &UiBinding| UiNode {
        bindings: vec![b.clone()],
        ..UiNode::new(id(4))
    };
    for b in (0..4)
        .map(|parts| turning_parts(press_x.clone(), parts))
        .chain([nan, chase_of_none, negative])
    {
        let commands = [
            Command::UiDeclare(Box::new(UiDeclare {
                slot: UiSlotId(1),
                kind: Some(UiSlotKind::Decoration(with(bound(&b)))),
                revision: 1,
            })),
            Command::UiPatch(UiPatch {
                slot: UiSlotId(1),
                ops: vec![UiOp::UpdateNode(bound(&b))],
                window: None,
                revision: 1,
                rebuild_id: None,
            }),
            Command::DeclareCursor(Box::new(DeclareCursor {
                id: CursorId(1),
                cursor: Some(CursorDecl {
                    look: CursorLook::Tree(Box::new(boxed(1, vec![bound(&b)]))),
                    hotspot: Point { x: 0.0, y: 0.0 },
                    scope: CursorScope::Everywhere,
                    form: CursorForm::Replace,
                    brightness: 0.0,
                    live: None,
                }),
            })),
        ];
        for command in commands {
            assert_eq!(command.version(), 5, "{b:?} in {command:?}");
            assert_eq!(
                check::version(&command, 4),
                Err(Rejected::NotInVersion {
                    needs: 5,
                    chosen: 4
                }),
                "{b:?}"
            );
        }
    }
    let negative_zero = UiBinding {
        spin_back_ms_per_degree: -0.0,
        ..press_x.clone()
    };
    for b in [&press_x, &negative_zero] {
        let none = Command::UiDeclare(Box::new(UiDeclare {
            slot: UiSlotId(1),
            kind: Some(UiSlotKind::Decoration(with(bound(b)))),
            revision: 1,
        }));
        assert_eq!(none.version(), 3, "{b:?}");
    }
}

/// Judgment-log 144.4 (verify-feasibility A-3 (a)): the captured state makes a declaration of
/// version 5 from its space or its rebuild atoms (outside the tree), so a session of version 4
/// refuses it whole (`NotInVersion`) before its decode or its check could matter; without it a
/// declaration stays of its tree's version.
#[test]
fn the_captured_state_makes_a_declaration_of_version_5() {
    use crate::check::{self, Rejected};
    use crate::contract::Command;
    let declare = |d: UiDecoration| {
        Command::UiDeclare(Box::new(UiDeclare {
            slot: UiSlotId(1),
            kind: Some(UiSlotKind::Decoration(d)),
            revision: 1,
        }))
    };
    let spaced_in = spaced(vec![
        state(UiStateAtom::Focused),
        state(UiStateAtom::Captured),
    ]);
    let mut rebuilt_on = plain();
    rebuilt_on.rebuild_on = Some(UiRebuildInputs {
        atoms: vec![state(UiStateAtom::Captured)],
        ..UiRebuildInputs::default()
    });
    for (what, d) in [("the space", spaced_in), ("the rebuild atoms", rebuilt_on)] {
        let command = declare(d);
        assert_eq!(command.version(), 5, "{what}");
        assert_eq!(
            check::version(&command, 4),
            Err(Rejected::NotInVersion {
                needs: 5,
                chosen: 4
            }),
            "{what}"
        );
        assert_eq!(check::version(&command, 5), Ok(()), "{what}");
    }
    let mut others = spaced(ATOMS.iter().copied().take(8).map(state).collect());
    others.rebuild_on = Some(UiRebuildInputs {
        atoms: ATOMS[8..].iter().copied().map(state).collect(),
        ..UiRebuildInputs::default()
    });
    assert_eq!(declare(others).version(), 3, "the other atoms");
    assert_eq!(declare(shader_filled(32, 0)).version(), 4);
}

/// m8-stage5-freeze 2 (`Command::version` by its contents): a UI declaration, a patch or a
/// cursor with a part of version 5 is of version 5 (a session of version 4 refuses it whole,
/// `NotInVersion`), over a shader fill's 4; without one each stays of its version.
#[test]
fn a_part_of_version_5_makes_a_ui_command_or_a_cursor_of_version_5() {
    use crate::check::{self, Rejected};
    use crate::contract::{
        Command, CursorDecl, CursorForm, CursorId, CursorLive, CursorLook, CursorScope,
        DeclareCursor, Point,
    };
    let declare = |d: UiDecoration| {
        Command::UiDeclare(Box::new(UiDeclare {
            slot: UiSlotId(1),
            kind: Some(UiSlotKind::Decoration(d)),
            revision: 1,
        }))
    };
    let animated = UiNode {
        animations: vec![UiPropertyAnimation {
            property: UiProperty::TextShadows,
            animation: UiAnimation::None,
        }],
        ..UiNode::new(id(4))
    };
    let mixed = UiNode {
        bindings: vec![UiBinding {
            target: UiBindTarget::TextShadowMix,
            source: UiInteraction::Pointer,
            component: UiInputComponent::X,
            stages: Vec::new(),
            mix_to: 0,
            chase: None,
            spin_back: None,
            spin_back_ms_per_degree: 0.0,
        }],
        ..UiNode::new(id(4))
    };
    let angled = UiNode {
        bindings: vec![angle(
            UiBindTarget::Rotation,
            UiInteraction::Pointer,
            Vec::new(),
        )],
        ..UiNode::new(id(4))
    };
    let mut both = shader_filled(32, 0);
    both.root.children[2]
        .style
        .as_mut()
        .expect("a style")
        .text_shadows = Some(Vec::new());
    for (what, d) in [
        ("empty text shadows", text_shadowed(Vec::new())),
        (
            "a text shadow",
            text_shadowed(vec![text_shadow(1.0, 0.0, 0.0)]),
        ),
        ("the animation", with(animated.clone())),
        ("the mix", with(mixed.clone())),
        ("the angle", with(angled.clone())),
        ("a fill and a text shadow", both),
    ] {
        let command = declare(d);
        assert_eq!(command.version(), 5, "{what}");
        assert_eq!(
            check::version(&command, 4),
            Err(Rejected::NotInVersion {
                needs: 5,
                chosen: 4
            }),
            "{what}"
        );
        assert_eq!(check::version(&command, 5), Ok(()), "{what}");
    }
    assert_eq!(declare(plain()).version(), 3);
    assert_eq!(declare(shader_filled(32, 0)).version(), 4);
    let patch = |ops| {
        Command::UiPatch(UiPatch {
            slot: UiSlotId(1),
            ops,
            window: None,
            revision: 1,
            rebuild_id: None,
        })
    };
    let shadowed = text_shadowed(vec![text_shadow(1.0, 0.0, 0.0)])
        .root
        .children[2]
        .clone();
    for (what, op) in [
        (
            "a style",
            UiOp::SetStyle(UiSetStyle {
                id: id(2),
                state: UiStyleState::Pressed,
                style: shadowed.style.clone(),
            }),
        ),
        ("a replaced node", UiOp::Replace(animated)),
        ("an updated node", UiOp::UpdateNode(mixed)),
        (
            "an inserted subtree",
            UiOp::Insert(UiInsert {
                parent: id(1),
                index: 0,
                node: boxed(9, vec![angled]),
            }),
        ),
    ] {
        assert_eq!(patch(vec![UiOp::Remove(id(2)), op]).version(), 5, "{what}");
    }
    assert_eq!(patch(vec![UiOp::Remove(id(2))]).version(), 3);
    let cursor = |look, live| {
        Command::DeclareCursor(Box::new(DeclareCursor {
            id: CursorId(1),
            cursor: Some(CursorDecl {
                look,
                hotspot: Point { x: 0.0, y: 0.0 },
                scope: CursorScope::Everywhere,
                form: CursorForm::Replace,
                brightness: 0.0,
                live,
            }),
        }))
    };
    let tree = |node: UiNode| CursorLook::Tree(Box::new(boxed(1, vec![node])));
    let live = Some(CursorLive { buttons: 0 });
    assert_eq!(cursor(tree(text(2, "x")), live).version(), 5);
    assert_eq!(cursor(CursorLook::Image(vec![1; 32]), live).version(), 5);
    assert_eq!(cursor(tree(shadowed), None).version(), 5);
    assert_eq!(cursor(tree(text(2, "x")), None).version(), 3);
    assert_eq!(
        cursor(tree(shader_filled(32, 0).root.children[2].clone()), None).version(),
        4
    );
}

#[test]
fn the_window_app_icon_and_has_icon_require_version_5() {
    use crate::check::{self, Rejected};
    use crate::contract::Command;

    let icon = UiNode {
        content: UiContent::WindowAppIcon,
        ..UiNode::new(id(4))
    };
    let declare = |d| {
        Command::UiDeclare(Box::new(UiDeclare {
            slot: UiSlotId(1),
            kind: Some(UiSlotKind::Decoration(checked(d))),
            revision: 1,
        }))
    };
    let mut rebuilt = plain();
    rebuilt.rebuild_on = Some(UiRebuildInputs {
        atoms: vec![state(UiStateAtom::HasIcon)],
        ..UiRebuildInputs::default()
    });
    let patch = |op| {
        Command::UiPatch(UiPatch {
            slot: UiSlotId(1),
            ops: vec![op],
            window: None,
            revision: 1,
            rebuild_id: None,
        })
    };
    for command in [
        declare(with(boxed(5, vec![icon.clone()]))),
        declare(spaced(vec![state(UiStateAtom::HasIcon)])),
        declare(rebuilt),
        patch(UiOp::Replace(icon.clone())),
        patch(UiOp::UpdateNode(icon.clone())),
        patch(UiOp::Insert(UiInsert {
            parent: id(1),
            index: 0,
            node: boxed(5, vec![icon]),
        })),
    ] {
        assert_eq!(command.version(), 5);
        for chosen in 2..=4 {
            assert_eq!(
                check::version(&command, chosen),
                Err(Rejected::NotInVersion { needs: 5, chosen })
            );
        }
        assert_eq!(check::version(&command, 5), Ok(()));
    }
}

// --- Patches (4.3's diffs, 4.3a's rows). ---

fn ops_on(d: &UiDecoration, ops: Vec<UiOp>) -> Result<UiDecoration, InvalidUi> {
    apply(d, &ops, Target::Slot)
}

fn ids(node: &UiNode) -> Vec<u32> {
    let mut out = vec![node.id.0];
    for child in &node.children {
        out.extend(ids(child));
    }
    out
}

#[test]
fn replace_takes_the_subtree_of_the_node_s_id() {
    let d = with(boxed(4, vec![text(5, "a")]));
    let after = ops_on(&d, vec![UiOp::Replace(boxed(4, vec![text(6, "b")]))]).expect("applied");
    assert_eq!(ids(&after.root), [1, 2, 3, 4, 6]);
    let root = ops_on(&d, vec![UiOp::Replace(boxed(1, vec![client(7)]))]).expect("applied");
    assert_eq!(ids(&root.root), [1, 7]);
    let unknown = ops_on(&d, vec![UiOp::Replace(text(99, "x"))]).expect("ignored");
    assert_eq!(unknown, d);
}

#[test]
fn insert_puts_a_node_among_a_box_s_children() {
    let d = plain();
    let insert = |parent, index| {
        UiOp::Insert(UiInsert {
            parent: id(parent),
            index,
            node: text(9, "new"),
        })
    };
    assert_eq!(
        ids(&ops_on(&d, vec![insert(1, 0)]).expect("applied").root),
        [1, 9, 2, 3]
    );
    assert_eq!(
        ids(&ops_on(&d, vec![insert(1, 7)]).expect("applied").root),
        [1, 2, 3, 9]
    );
    assert_eq!(ops_on(&d, vec![insert(42, 0)]).expect("ignored"), d);
    assert_eq!(
        ops_on(&d, vec![insert(2, 0)]),
        Err(InvalidUi::ChildrenOfLeaf(id(2)))
    );
}

#[test]
fn remove_takes_a_subtree_away_but_never_the_root() {
    let d = with(boxed(4, vec![text(5, "a")]));
    assert_eq!(
        ids(&ops_on(&d, vec![UiOp::Remove(id(4))]).expect("applied").root),
        [1, 2, 3]
    );
    assert_eq!(ops_on(&d, vec![UiOp::Remove(id(42))]).expect("ignored"), d);
    assert_eq!(
        ops_on(&d, vec![UiOp::Remove(id(1))]),
        Err(InvalidUi::RootRemoved)
    );
}

#[test]
fn set_style_replaces_one_state_s_style_whole() {
    let base = UiStyle {
        opacity: Some(0.5),
        rotation: Some(3.0),
        ..UiStyle::default()
    };
    let d = with(UiNode {
        style: Some(base),
        hover: Some(UiStyle::default()),
        ..UiNode::new(id(4))
    });
    let new = UiStyle {
        opacity: Some(0.25),
        ..UiStyle::default()
    };
    let set = |state, style| {
        UiOp::SetStyle(UiSetStyle {
            id: id(4),
            state,
            style,
        })
    };
    let after = ops_on(&d, vec![set(UiStyleState::Base, Some(new.clone()))]).expect("applied");
    assert_eq!(after.root.children[2].style, Some(new.clone()));
    let after = ops_on(
        &d,
        vec![
            set(UiStyleState::Hover, None),
            set(UiStyleState::Pressed, Some(new.clone())),
        ],
    )
    .expect("applied");
    assert_eq!(after.root.children[2].hover, None);
    assert_eq!(after.root.children[2].pressed, Some(new));
}

#[test]
fn set_text_is_for_text_nodes() {
    let d = with(text(4, "old"));
    let set = |n, literal: &str| {
        UiOp::SetText(UiSetText {
            id: id(n),
            text: UiText::Literal(literal.into()),
        })
    };
    let after = ops_on(&d, vec![set(4, "new")]).expect("applied");
    assert_eq!(after.root.children[2], text(4, "new"));
    assert_eq!(ops_on(&d, vec![set(42, "x")]).expect("ignored"), d);
    assert_eq!(
        ops_on(&d, vec![set(1, "x")]),
        Err(InvalidUi::TextOfAnotherNode(id(1)))
    );
}

#[test]
fn set_insets_replaces_both_of_a_slot_s_never_a_window_s() {
    let d = plain();
    let op = UiOp::SetInsets(UiSetInsets {
        insets: UiInsets {
            top: 1,
            right: 2,
            bottom: 3,
            left: 4,
        },
        cases: vec![UiInsetsCase {
            when: UiMask::of([0]),
            insets: UiInsets::default(),
        }],
    });
    let after = apply(&d, std::slice::from_ref(&op), Target::Slot).expect("applied");
    assert_eq!(after.insets.map(|i| (i.top, i.left)), Some((1, 4)));
    assert_eq!(after.insets_cases.len(), 1);
    assert_eq!(
        apply(&d, &[op], Target::Window),
        Err(InvalidUi::InsetsOfWindow)
    );
}

#[test]
fn set_motion_replaces_a_node_s_tracks() {
    let tracks = vec![track(
        UiTrigger::Appear,
        vec![segment(opacity(0.0), 0, 10)],
        None,
    )];
    let d = with(UiNode {
        motion: Some(UiMotion {
            tracks: tracks.clone(),
        }),
        ..UiNode::new(id(4))
    });
    let set = |motion| UiOp::SetMotion(UiSetMotion { id: id(4), motion });
    assert_eq!(
        ops_on(&d, vec![set(None)]).expect("applied").root.children[2].motion,
        None
    );
    let new = UiMotion {
        tracks: vec![track(
            UiTrigger::Click,
            vec![segment(opacity(1.0), 0, 10)],
            None,
        )],
    };
    assert_eq!(
        ops_on(&d, vec![set(Some(new.clone()))])
            .expect("applied")
            .root
            .children[2]
            .motion,
        Some(new)
    );
}

#[test]
fn update_node_keeps_the_children_and_takes_none() {
    let d = with(boxed(4, vec![text(5, "child")]));
    let update = UiNode {
        role: Some(UiRole::Custom),
        ..UiNode::new(id(4))
    };
    let after = ops_on(&d, vec![UiOp::UpdateNode(update)]).expect("applied");
    assert_eq!(after.root.children[2].role, Some(UiRole::Custom));
    assert_eq!(ids(&after.root.children[2]), [4, 5]);
    assert_eq!(
        ops_on(&d, vec![UiOp::UpdateNode(boxed(4, vec![text(6, "x")]))]),
        Err(InvalidUi::UpdateWithChildren)
    );
    assert_eq!(
        ops_on(&d, vec![UiOp::UpdateNode(UiNode::new(id(42)))]).expect("ignored"),
        d
    );
}

#[test]
fn a_patch_has_at_most_1024_operations() {
    let d = plain();
    let removes = |n: usize| (0..n).map(|_| UiOp::Remove(id(42))).collect::<Vec<_>>();
    assert!(ops_on(&d, removes(1024)).is_ok());
    assert_eq!(ops_on(&d, removes(1025)), Err(InvalidUi::TooManyOps(1025)));
}

// --- The tree on the way: after every operation, not only after the last (ADR-031 decision 8). ---

/// A chain of `depth` boxes of the ids from `from`, its leaf the last (an empty box).
fn boxes(from: u32, depth: u32) -> UiNode {
    let mut node = boxed(from + depth - 1, Vec::new());
    for n in (from..from + depth - 1).rev() {
        node = boxed(n, vec![node]);
    }
    node
}

/// A box of id `from` over the boxes of the next ids: `count` nodes in all.
fn fan(from: u32, count: u32) -> UiNode {
    boxed(
        from,
        (from + 1..from + count)
            .map(|n| UiNode::new(id(n)))
            .collect(),
    )
}

fn insert(parent: u32, node: UiNode) -> UiOp {
    UiOp::Insert(UiInsert {
        parent: id(parent),
        index: 0,
        node,
    })
}

/// 1024 inserts of a chain of 32 boxes, each into the leaf of the chain before it, the first
/// into `parent`: a tree 32,768 deep if nothing refused it on the way.
fn deep_by_shallow_inserts(parent: u32) -> Vec<UiOp> {
    let mut at = parent;
    (0..1024)
        .map(|k| {
            let from = 100 + 32 * k;
            let op = insert(at, boxes(from, 32));
            at = from + 31;
            op
        })
        .collect()
}

fn not_finite_style() -> UiStyle {
    UiStyle {
        opacity: Some(f32::NAN),
        ..UiStyle::default()
    }
}

fn set_style_of(n: u32, state: UiStyleState, style: Option<UiStyle>) -> UiOp {
    UiOp::SetStyle(UiSetStyle {
        id: id(n),
        state,
        style,
    })
}

#[test]
fn a_patch_that_grows_deep_by_shallow_inserts_is_refused_whole() {
    let d = with(boxed(4, Vec::new()));
    let ops = deep_by_shallow_inserts(4);
    assert_eq!(ops_on(&d, ops.clone()), Err(InvalidUi::TooDeep));
    assert_eq!(apply(&d, &ops, Target::Window), Err(InvalidUi::TooDeep));
    let declarations = declared(vec![declare(0, 7, 1, Some(d))]);
    let applied = run(
        &declarations,
        vec![
            patch(1, 7, 1, None, ops.clone()),
            patch(2, 7, 1, Some(1), ops.clone()),
        ],
    );
    assert_eq!(
        applied.refused,
        [
            refusal(1, 7, UiRefusal::Invalid(InvalidUi::TooDeep)),
            refusal(2, 7, UiRefusal::Invalid(InvalidUi::TooDeep)),
        ]
    );
    assert_eq!(applied.declarations, declarations);
    // The diff names no node of the slot's tree, so it is taken; the slot's patch that gives
    // the tree node 4 makes it grow deep, and it no longer applies.
    let bare = declared(vec![declare(0, 7, 1, Some(plain()))]);
    let diffed = declared_after(&bare, vec![patch(0, 7, 1, Some(1), ops)]);
    let applied = run(
        &diffed,
        vec![patch(1, 7, 1, None, vec![insert(1, boxed(4, Vec::new()))])],
    );
    assert_eq!(applied.refused, []);
    assert_eq!(
        applied.dropped,
        [DroppedPatch {
            index: 1,
            slot: UiSlotId(7),
            window: window_id(1),
            why: DroppedWhy::NoLongerApplies,
        }]
    );
}

#[test]
fn a_patch_deeper_than_64_on_the_way_is_refused() {
    // Node 4 is at depth 2.
    let d = with(boxed(4, Vec::new()));
    let through = |depth| vec![insert(4, boxes(10, depth)), UiOp::Remove(id(10))];
    assert_eq!(ops_on(&d, through(62)).expect("applied"), d);
    assert_eq!(ops_on(&d, through(63)), Err(InvalidUi::TooDeep));
    assert_eq!(
        apply(&d, &through(63), Target::Window),
        Err(InvalidUi::TooDeep)
    );
    // A replaced subtree's root takes its node's depth.
    let replaced = |depth| {
        vec![
            UiOp::Replace(boxed(4, vec![boxes(10, depth)])),
            UiOp::Replace(boxed(4, Vec::new())),
        ]
    };
    assert_eq!(ops_on(&d, replaced(62)).expect("applied"), d);
    assert_eq!(ops_on(&d, replaced(63)), Err(InvalidUi::TooDeep));
}

#[test]
fn a_patch_past_4096_nodes_on_the_way_is_refused() {
    // 4 nodes.
    let d = with(boxed(4, Vec::new()));
    let through = |count| vec![insert(4, fan(10, count)), UiOp::Remove(id(10))];
    assert_eq!(ops_on(&d, through(4092)).expect("applied"), d);
    assert_eq!(
        ops_on(&d, through(4093)),
        Err(InvalidUi::TooManyNodes(4097))
    );
    assert_eq!(
        apply(&d, &through(4093), Target::Window),
        Err(InvalidUi::TooManyNodes(4097))
    );
    // A replace and a remove count what they take away.
    let swaps = vec![
        insert(4, fan(10, 4092)),
        UiOp::Replace(boxed(10, Vec::new())),
        insert(4, fan(20_000, 4091)),
        UiOp::Remove(id(20_000)),
        insert(4, fan(30_000, 4091)),
    ];
    let after = ops_on(&d, swaps).expect("applied");
    assert_eq!(check(after).expect("taken").counts.nodes, 4096);
    let past = vec![
        insert(4, fan(10, 4092)),
        UiOp::Replace(fan(10, 2)),
        insert(4, fan(20_000, 4091)),
    ];
    assert_eq!(ops_on(&d, past), Err(InvalidUi::TooManyNodes(4097)));
}

#[test]
fn a_value_not_finite_or_past_a_cap_on_the_way_is_refused() {
    let d = with(UiNode {
        style: Some(UiStyle::default()),
        ..UiNode::new(id(4))
    });
    let nan = || Some(not_finite_style());
    let not_finite = |ops: Vec<UiOp>| {
        for target in [Target::Slot, Target::Window] {
            assert!(
                matches!(apply(&d, &ops, target), Err(InvalidUi::NotFinite(_))),
                "{ops:?} on {target:?}"
            );
        }
    };
    not_finite(vec![
        set_style_of(4, UiStyleState::Base, nan()),
        set_style_of(4, UiStyleState::Base, Some(UiStyle::default())),
    ]);
    not_finite(vec![
        set_style_of(4, UiStyleState::Hover, nan()),
        set_style_of(4, UiStyleState::Hover, None),
    ]);
    not_finite(vec![
        insert(
            1,
            UiNode {
                style: nan(),
                ..UiNode::new(id(9))
            },
        ),
        UiOp::Remove(id(9)),
    ]);
    not_finite(vec![
        UiOp::UpdateNode(UiNode {
            style: nan(),
            ..UiNode::new(id(4))
        }),
        UiOp::UpdateNode(UiNode::new(id(4))),
    ]);
    let moving = UiMotion {
        tracks: vec![track(
            UiTrigger::Appear,
            vec![segment(opacity(f32::NAN), 0, 10)],
            None,
        )],
    };
    not_finite(vec![
        UiOp::SetMotion(UiSetMotion {
            id: id(4),
            motion: Some(moving),
        }),
        UiOp::SetMotion(UiSetMotion {
            id: id(4),
            motion: None,
        }),
    ]);
    // Past a cap of one node or of the insets.
    let texted = with(text(4, "old"));
    let set = |literal: String| {
        UiOp::SetText(UiSetText {
            id: id(4),
            text: UiText::Literal(literal),
        })
    };
    assert_eq!(
        ops_on(&texted, vec![set("a".repeat(4097)), set("new".into())]),
        Err(InvalidUi::LiteralTooLong(4097))
    );
    let insets = |cases: usize| {
        UiOp::SetInsets(UiSetInsets {
            insets: UiInsets::default(),
            cases: vec![
                UiInsetsCase {
                    when: UiMask::of([0]),
                    insets: UiInsets::default(),
                };
                cases
            ],
        })
    };
    assert_eq!(
        ops_on(&d, vec![insets(17), insets(0)]),
        Err(InvalidUi::TooManyInsetsCases(17))
    );
    // An operation that names an id the tree does not have is passed over, its values too
    // (decision 17).
    assert_eq!(
        ops_on(&d, vec![set_style_of(42, UiStyleState::Base, nan())]).expect("ignored"),
        d
    );
}

// --- The declarations and a batch (the table of `ui`, 4.3a's slots, patches, rebuilds). ---

fn window_id(n: u32) -> PolicyWindowId {
    PolicyWindowId {
        index: n,
        generation: 1,
    }
}

fn world(windows: &[u32]) -> World {
    World {
        serial: 1,
        outputs: Vec::new(),
        windows: windows
            .iter()
            .map(|&n| WindowInfo {
                id: window_id(n),
                app_id: "foot".into(),
                title: "t".into(),
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                },
                output: None,
                state: WindowState::Normal,
                minimized: false,
                hidden_by_policy: false,
                parent: None,
                home: None,
                tag: String::new(),
                group: None,
                modal: false,
                toplevel_tag: String::new(),
                toplevel_description: String::new(),
            })
            .collect(),
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: OwnerKind::None,
        pointer: None,
        groups: Vec::new(),
    }
}

fn declare(index: u32, slot: u32, revision: u32, d: Option<UiDecoration>) -> UiChange {
    UiChange::Declare {
        index,
        declare: Box::new(UiDeclare {
            slot: UiSlotId(slot),
            kind: d.map(UiSlotKind::Decoration),
            revision,
        }),
    }
}

fn patch(index: u32, slot: u32, revision: u32, window: Option<u32>, ops: Vec<UiOp>) -> UiChange {
    UiChange::Patch {
        index,
        patch: UiPatch {
            slot: UiSlotId(slot),
            ops,
            window: window.map(window_id),
            revision,
            rebuild_id: None,
        },
    }
}

fn answering(change: UiChange, rebuild_id: u32) -> UiChange {
    match change {
        UiChange::Patch { index, mut patch } => {
            patch.rebuild_id = Some(rebuild_id);
            UiChange::Patch { index, patch }
        }
        other => other,
    }
}

fn every_image(_: &[u8]) -> bool {
    true
}

fn run(before: &UiDeclarations, changes: Vec<UiChange>) -> UiApplied {
    run_told(before, changes, &())
}

fn run_told(
    before: &UiDeclarations,
    changes: Vec<UiChange>,
    notices: &impl ToldNotices,
) -> UiApplied {
    before.apply(&changes, &world(&[1, 2]), &every_image, notices)
}

fn declared(changes: Vec<UiChange>) -> UiDeclarations {
    let applied = run(&UiDeclarations::default(), changes);
    assert_eq!(applied.refused, []);
    applied.declarations
}

fn slot_ids(d: &UiDeclarations) -> Vec<(u32, u32)> {
    d.slots()
        .map(|(slot, revision, _)| (slot.0, revision))
        .collect()
}

fn refusal(index: u32, slot: u32, why: UiRefusal) -> RefusedDeclaration {
    why.told(index, UiSlotId(slot))
}

#[test]
fn a_declaration_replaces_its_slot_in_place_or_comes_last() {
    let d = declared(vec![
        declare(0, 7, 1, Some(plain())),
        declare(1, 8, 1, Some(plain())),
        declare(2, 7, 2, Some(with(text(4, "again")))),
    ]);
    assert_eq!(slot_ids(&d), [(7, 2), (8, 1)]);
    let forgotten = run(&d, vec![declare(0, 7, 3, None), declare(1, 42, 1, None)]);
    assert_eq!(forgotten.refused, []);
    assert_eq!(slot_ids(&forgotten.declarations), [(8, 1)]);
}

#[test]
fn a_declaration_of_revision_0_or_invalid_is_refused_and_changes_nothing() {
    let d = declared(vec![declare(0, 7, 1, Some(plain()))]);
    let applied = run(
        &d,
        vec![
            declare(3, 7, 0, Some(plain())),
            declare(4, 7, 2, Some(with(client(9)))),
        ],
    );
    assert_eq!(
        applied.refused,
        [
            refusal(3, 7, UiRefusal::Invalid(InvalidUi::ZeroRevision)),
            refusal(4, 7, UiRefusal::Invalid(InvalidUi::ClientAreas(2))),
        ]
    );
    assert_eq!(applied.declarations, d);
    assert_eq!(applied.refused[0].reason, Some(DeclarationRefusal::Invalid));
    assert_eq!(applied.refused[0].kind, DeclarationKind::Ui);
}

#[test]
fn there_are_at_most_64_slots_and_one_of_the_default_package() {
    let many: Vec<UiChange> = (0..64).map(|n| declare(n, n, 1, Some(plain()))).collect();
    let d = declared(many);
    let applied = run(
        &d,
        vec![
            declare(0, 64, 1, Some(plain())),
            declare(1, 3, 2, Some(plain())),
        ],
    );
    assert_eq!(
        applied.refused,
        [refusal(0, 64, UiRefusal::Invalid(InvalidUi::TooManySlots))]
    );
    let package = || {
        let mut p = plain();
        p.default_package = true;
        p
    };
    let d = declared(vec![declare(0, 1, 1, Some(package()))]);
    let applied = run(
        &d,
        vec![
            declare(0, 2, 1, Some(package())),
            declare(1, 1, 2, Some(package())),
        ],
    );
    assert_eq!(
        applied.refused,
        [refusal(
            0,
            2,
            UiRefusal::Invalid(InvalidUi::TwoDefaultPackages)
        )]
    );
    assert_eq!(slot_ids(&applied.declarations), [(1, 2)]);
}

#[test]
fn a_declaration_that_names_an_image_not_held_is_refused() {
    let d = with(UiNode {
        content: UiContent::ImageKey(vec![9; 32]),
        ..UiNode::new(id(4))
    });
    let held = |key: &[u8]| key != [9; 32];
    let changes = [declare(2, 7, 1, Some(d))];
    let applied = UiDeclarations::default().apply(&changes, &world(&[]), &held, &());
    assert_eq!(
        applied.refused,
        [refusal(2, 7, UiRefusal::UnknownImage(vec![9; 32]))]
    );
    assert_eq!(applied.refused[0].image, vec![9; 32]);
    assert_eq!(applied.declarations, UiDeclarations::default());
}

/// J-4821 (J-4380 (1)): a slot keeps the keys of the images its tree names, as its check found
/// them, through its declaration and its patches (what reads them needs no check again).
#[test]
fn a_slot_keeps_the_keys_of_the_images_its_tree_names() {
    let image = |n: u32, key: u8| UiNode {
        content: UiContent::ImageKey(vec![key; 32]),
        ..UiNode::new(id(n))
    };
    let d = declared(vec![
        declare(0, 7, 1, Some(with(image(4, 9)))),
        declare(1, 8, 1, Some(plain())),
    ]);
    assert_eq!(d.images_of(UiSlotId(7)), [vec![9; 32]]);
    assert_eq!(d.images_of(UiSlotId(8)), [] as [Vec<u8>; 0]);
    assert_eq!(
        d.images_of(UiSlotId(42)),
        [] as [Vec<u8>; 0],
        "a slot not declared"
    );
    let applied = run(
        &d,
        vec![
            patch(0, 7, 1, None, vec![UiOp::Replace(image(4, 5))]),
            patch(
                1,
                8,
                1,
                None,
                vec![UiOp::Insert(UiInsert {
                    parent: id(1),
                    index: 9,
                    node: image(4, 6),
                })],
            ),
        ],
    );
    assert_eq!(applied.refused, []);
    let d = applied.declarations;
    assert_eq!(d.images_of(UiSlotId(7)), [vec![5; 32]]);
    assert_eq!(d.images_of(UiSlotId(8)), [vec![6; 32]]);
    let d = declared_after(&d, vec![declare(0, 7, 2, Some(plain()))]);
    assert_eq!(d.images_of(UiSlotId(7)), [] as [Vec<u8>; 0]);
}

/// J-4380 (I4-2's measure; judgment-log J-4997): the declarations share each slot's tree: a
/// batch leaves the trees of the slots it does not change the same `Arc`, a slot it declares
/// or patches has a new one, and the shared trees are the slots' trees.
#[test]
fn a_batch_shares_the_trees_of_the_slots_it_leaves() {
    let d = declared(vec![
        declare(0, 7, 1, Some(plain())),
        declare(1, 8, 1, Some(plain())),
        declare(2, 9, 1, Some(plain())),
    ]);
    let before: Vec<Arc<UiDecoration>> = d.shared_slots().map(|(_, _, t)| Arc::clone(t)).collect();
    let after = declared_after(
        &d,
        vec![
            declare(0, 8, 2, Some(wide(3))),
            patch(
                1,
                9,
                1,
                None,
                vec![UiOp::SetText(UiSetText {
                    id: id(2),
                    text: UiText::Literal("x".into()),
                })],
            ),
        ],
    );
    let shared: Vec<&Arc<UiDecoration>> = after.shared_slots().map(|(_, _, t)| t).collect();
    assert!(
        Arc::ptr_eq(shared[0], &before[0]),
        "slot 7 is left as it was"
    );
    assert!(
        !Arc::ptr_eq(shared[1], &before[1]),
        "slot 8 is declared anew"
    );
    assert!(!Arc::ptr_eq(shared[2], &before[2]), "slot 9 is patched");
    assert!(
        after
            .shared_slots()
            .map(|(s, r, t)| (s, r, &**t))
            .eq(after.slots()),
        "the shared trees are the slots' trees"
    );
}

#[test]
fn a_slot_s_patch_of_another_revision_is_stale() {
    let d = declared(vec![declare(0, 7, 5, Some(plain()))]);
    let set = vec![UiOp::SetText(UiSetText {
        id: id(2),
        text: UiText::Literal("x".into()),
    })];
    let applied = run(
        &d,
        vec![
            patch(1, 7, 4, None, set.clone()),
            patch(2, 8, 5, None, set.clone()),
        ],
    );
    assert_eq!(
        applied.refused,
        [
            refusal(1, 7, UiRefusal::Stale(UiSlotId(7))),
            refusal(2, 8, UiRefusal::Stale(UiSlotId(8))),
        ]
    );
    assert_eq!(applied.refused[0].reason, Some(DeclarationRefusal::Stale));
    let applied = run(&d, vec![patch(1, 7, 5, None, set)]);
    assert_eq!(applied.refused, []);
    let (_, revision, tree) = applied.declarations.slots().next().expect("a slot");
    assert_eq!(revision, 5);
    assert_eq!(
        tree.root.children[0].content,
        UiContent::Text(UiText::Literal("x".into()))
    );
}

#[test]
fn a_patch_applies_whole_or_not_at_all() {
    let d = declared(vec![declare(0, 7, 1, Some(plain()))]);
    let atomic = vec![
        UiOp::Insert(UiInsert {
            parent: id(1),
            index: 0,
            node: text(4, "a"),
        }),
        UiOp::Insert(UiInsert {
            parent: id(1),
            index: 0,
            node: text(5, "b"),
        }),
        UiOp::Remove(id(1)),
    ];
    let applied = run(&d, vec![patch(3, 7, 1, None, atomic)]);
    assert_eq!(
        applied.refused,
        [refusal(3, 7, UiRefusal::Invalid(InvalidUi::RootRemoved))]
    );
    assert_eq!(applied.declarations, d);
    let leaf = vec![UiOp::Insert(UiInsert {
        parent: id(2),
        index: 0,
        node: text(5, "b"),
    })];
    let applied = run(&d, vec![patch(4, 7, 1, None, leaf)]);
    assert_eq!(
        applied.refused,
        [refusal(
            4,
            7,
            UiRefusal::Invalid(InvalidUi::ChildrenOfLeaf(id(2)))
        )]
    );
    let doubled = vec![UiOp::Insert(UiInsert {
        parent: id(1),
        index: 0,
        node: text(2, "again"),
    })];
    let applied = run(&d, vec![patch(5, 7, 1, None, doubled)]);
    assert_eq!(
        applied.refused,
        [refusal(
            5,
            7,
            UiRefusal::Invalid(InvalidUi::DuplicateId(id(2)))
        )]
    );
}

fn title_of(d: &UiDeclarations, window: Option<u32>) -> UiContent {
    let tree = match window {
        Some(w) => d.instance(UiSlotId(7), window_id(w)),
        None => d.slots().next().map(|(_, _, tree)| tree),
    };
    tree.expect("a tree").root.children[0].content.clone()
}

fn set_title(literal: &str) -> Vec<UiOp> {
    vec![UiOp::SetText(UiSetText {
        id: id(2),
        text: UiText::Literal(literal.into()),
    })]
}

fn literal(s: &str) -> UiContent {
    UiContent::Text(UiText::Literal(s.into()))
}

#[test]
fn a_window_s_patch_is_its_whole_diff_from_the_slot_s_tree() {
    let d = declared(vec![declare(0, 7, 1, Some(plain()))]);
    let d = declared_after(&d, vec![patch(0, 7, 1, Some(1), set_title("one"))]);
    assert_eq!(title_of(&d, Some(1)), literal("one"));
    assert_eq!(title_of(&d, Some(2)), UiContent::Text(UiText::WindowTitle));
    assert_eq!(title_of(&d, None), UiContent::Text(UiText::WindowTitle));
    assert_eq!(d.diffs_of(UiSlotId(7)).collect::<Vec<_>>(), [window_id(1)]);
    // The next one replaces it: from the slot's tree, not from the window's.
    let insert = vec![UiOp::Insert(UiInsert {
        parent: id(1),
        index: 9,
        node: text(4, "x"),
    })];
    let d = declared_after(&d, vec![patch(0, 7, 1, Some(1), insert)]);
    assert_eq!(title_of(&d, Some(1)), UiContent::Text(UiText::WindowTitle));
    assert_eq!(
        ids(&d.instance(UiSlotId(7), window_id(1)).expect("a tree").root),
        [1, 2, 3, 4]
    );
    // No operations: no diff.
    let d = declared_after(&d, vec![patch(0, 7, 1, Some(1), Vec::new())]);
    assert_eq!(d.diffs_of(UiSlotId(7)).count(), 0);
}

fn declared_after(before: &UiDeclarations, changes: Vec<UiChange>) -> UiDeclarations {
    let applied = run(before, changes);
    assert_eq!(applied.refused, []);
    assert_eq!(applied.dropped, []);
    applied.declarations
}

#[test]
fn a_window_s_patch_of_another_revision_or_window_is_dropped() {
    let d = declared(vec![declare(0, 7, 2, Some(plain()))]);
    let applied = run(
        &d,
        vec![
            answering(patch(0, 7, 1, Some(1), set_title("old")), 5),
            patch(1, 8, 2, Some(1), set_title("no slot")),
            answering(patch(2, 7, 2, Some(42), set_title("no window")), 6),
        ],
    );
    assert_eq!(applied.refused, []);
    assert_eq!(applied.declarations, d);
    let dropped = |index, slot, window, why| DroppedPatch {
        index,
        slot: UiSlotId(slot),
        window: window_id(window),
        why,
    };
    assert_eq!(
        applied.dropped,
        [
            dropped(0, 7, 1, DroppedWhy::Stale),
            dropped(1, 8, 1, DroppedWhy::Stale),
            dropped(2, 7, 42, DroppedWhy::UnknownWindow),
        ]
    );
    assert_eq!(applied.answers, []);
}

#[test]
fn a_window_s_patch_never_sets_insets_or_loses_the_client_area() {
    let d = declared(vec![declare(0, 7, 1, Some(plain()))]);
    let insets = vec![UiOp::SetInsets(UiSetInsets {
        insets: UiInsets::default(),
        cases: Vec::new(),
    })];
    let no_client = vec![UiOp::Replace(boxed(1, vec![text(2, "t")]))];
    let applied = run(
        &d,
        vec![
            patch(0, 7, 1, Some(1), insets),
            patch(1, 7, 1, Some(1), no_client),
        ],
    );
    assert_eq!(
        applied.refused,
        [
            refusal(0, 7, UiRefusal::Invalid(InvalidUi::InsetsOfWindow)),
            refusal(1, 7, UiRefusal::Invalid(InvalidUi::ClientAreas(0))),
        ]
    );
    assert_eq!(applied.declarations, d);
}

#[test]
fn a_window_s_patch_with_a_rebuild_id_answers_applied_or_not() {
    let d = declared(vec![declare(0, 7, 1, Some(plain()))]);
    let applied = run(
        &d,
        vec![
            answering(patch(0, 7, 1, Some(1), set_title("one")), 10),
            answering(patch(1, 7, 1, Some(2), vec![UiOp::Remove(id(1))]), 11),
            patch(2, 7, 1, Some(2), set_title("two")),
        ],
    );
    assert_eq!(
        applied.answers,
        [
            RebuildAnswer {
                slot: UiSlotId(7),
                window: window_id(1),
                rebuild_id: 10,
                applied: true,
            },
            RebuildAnswer {
                slot: UiSlotId(7),
                window: window_id(2),
                rebuild_id: 11,
                applied: false,
            },
        ]
    );
    assert_eq!(applied.refused.len(), 1);
    assert_eq!(title_of(&applied.declarations, Some(2)), literal("two"));
}

/// Notices 10 to 13 of window 1's in slot 7, in that order, the one of `answered` answered last.
struct Told {
    answered: Option<u64>,
}

impl ToldNotices for Told {
    fn place_of(&self, slot: UiSlotId, window: PolicyWindowId, rebuild_id: u32) -> Option<u64> {
        let told = (slot, window) == (UiSlotId(7), window_id(1)) && (10..=13).contains(&rebuild_id);
        told.then_some(u64::from(rebuild_id))
    }

    fn answered(&self, slot: UiSlotId, window: PolicyWindowId) -> Option<u64> {
        (self.answered).filter(|_| (slot, window) == (UiSlotId(7), window_id(1)))
    }
}

/// The answers to a window's notices may come in any order: the tree of the latest stays, within a
/// batch as across them, and a patch of no notice stands wherever it comes.
#[test]
fn an_answer_to_a_notice_before_the_last_one_answered_is_dropped() {
    let d = declared(vec![declare(0, 7, 1, Some(plain()))]);
    let answer = |index, title, id| answering(patch(index, 7, 1, Some(1), set_title(title)), id);
    let titled = |applied: &UiApplied| title_of(&applied.declarations, Some(1));
    let applied_of = |applied: &UiApplied| -> Vec<(u32, bool)> {
        (applied.answers.iter())
            .map(|answer| (answer.rebuild_id, answer.applied))
            .collect()
    };
    let told = |answered| Told { answered };

    let batch = vec![answer(0, "two", 12), answer(1, "one", 11)];
    let applied = run_told(&d, batch, &told(None));
    assert_eq!(titled(&applied), literal("two"));
    assert_eq!(applied_of(&applied), [(12, true), (11, false)]);
    assert_eq!(
        applied.dropped,
        [DroppedPatch {
            index: 1,
            slot: UiSlotId(7),
            window: window_id(1),
            why: DroppedWhy::Superseded,
        }]
    );
    assert_eq!(applied.refused, []);

    let d = applied.declarations;
    for (id, taken) in [(10, false), (12, true), (13, true), (9, false), (14, false)] {
        let applied = run_told(&d, vec![answer(0, "next", id)], &told(Some(12)));
        assert_eq!(applied_of(&applied), [(id, taken)]);
        let shows = literal(if taken { "next" } else { "two" });
        assert_eq!(titled(&applied), shows, "{id}");
    }
    // While none was answered, any is taken, one kokeWM knows nothing of too.
    for id in [9, 10, 13] {
        let applied = run_told(&d, vec![answer(0, "late", id)], &told(None));
        assert_eq!(titled(&applied), literal("late"), "{id}");
    }
    let unasked = vec![patch(0, 7, 1, Some(1), set_title("unasked"))];
    let applied = run_told(&d, unasked, &told(Some(13)));
    assert_eq!(titled(&applied), literal("unasked"));
}

/// What the batch applied to the windows is told in its order, though nothing changed by it.
#[test]
fn the_windows_patches_applied_are_told_in_order() {
    let d = declared(vec![declare(0, 7, 1, Some(plain()))]);
    let d = declared_after(&d, vec![patch(0, 7, 1, Some(1), set_title("one"))]);
    let patched = |window, rebuild_id| PatchedWindow {
        slot: UiSlotId(7),
        window: window_id(window),
        rebuild_id,
    };
    let applied = run(
        &d,
        vec![
            answering(patch(0, 7, 1, Some(1), set_title("one")), 10),
            patch(1, 7, 1, Some(2), vec![UiOp::Remove(id(1))]),
            patch(2, 7, 1, Some(2), set_title("two")),
            patch(3, 7, 1, Some(1), set_title("one")),
        ],
    );
    assert_eq!(
        applied.patched,
        [patched(1, Some(10)), patched(2, None), patched(1, None)]
    );
}

#[test]
fn a_slot_s_patch_keeps_the_windows_diffs_that_still_apply() {
    let d = declared(vec![declare(0, 7, 1, Some(with(boxed(4, Vec::new()))))]);
    let d = declared_after(
        &d,
        vec![
            patch(0, 7, 1, Some(1), set_title("one")),
            patch(
                1,
                7,
                1,
                Some(2),
                vec![UiOp::Insert(UiInsert {
                    parent: id(4),
                    index: 0,
                    node: text(5, "five"),
                })],
            ),
        ],
    );
    // The slot's patch gives node 5 to the slot's tree: window 2's diff no longer applies.
    let applied = run(
        &d,
        vec![patch(
            3,
            7,
            1,
            None,
            vec![UiOp::Insert(UiInsert {
                parent: id(1),
                index: 0,
                node: text(5, "slot"),
            })],
        )],
    );
    assert_eq!(applied.refused, []);
    assert_eq!(
        applied.dropped,
        [DroppedPatch {
            index: 3,
            slot: UiSlotId(7),
            window: window_id(2),
            why: DroppedWhy::NoLongerApplies,
        }]
    );
    let after = applied.declarations;
    assert_eq!(
        after.diffs_of(UiSlotId(7)).collect::<Vec<_>>(),
        [window_id(1)]
    );
    let one = after.instance(UiSlotId(7), window_id(1)).expect("a tree");
    assert_eq!(ids(&one.root), [1, 5, 2, 3, 4]);
    assert_eq!(one.root.children[1].content, literal("one"));
}

#[test]
fn a_window_s_diff_past_a_cap_on_the_way_after_a_slot_s_patch_no_longer_applies() {
    let three = world(&[1, 2, 3]);
    let run3 = |before: &UiDeclarations, changes: Vec<UiChange>| {
        before.apply(&changes, &three, &every_image, &())
    };
    let d = declared(vec![declare(0, 7, 1, Some(plain()))]);
    // Each diff names node 4, which the slot's tree does not have yet: passed over, taken.
    let diffs = vec![
        patch(
            0,
            7,
            1,
            Some(1),
            vec![insert(4, boxes(10, 63)), UiOp::Remove(id(10))],
        ),
        patch(
            1,
            7,
            1,
            Some(2),
            vec![insert(4, fan(10, 4093)), UiOp::Remove(id(10))],
        ),
        patch(
            2,
            7,
            1,
            Some(3),
            vec![
                set_style_of(4, UiStyleState::Base, Some(not_finite_style())),
                set_style_of(4, UiStyleState::Base, None),
            ],
        ),
    ];
    let taken = run3(&d, diffs);
    assert_eq!((taken.refused, taken.dropped), (Vec::new(), Vec::new()));
    let applied = run3(
        &taken.declarations,
        vec![patch(3, 7, 1, None, vec![insert(1, boxed(4, Vec::new()))])],
    );
    assert_eq!(applied.refused, []);
    let dropped = |window| DroppedPatch {
        index: 3,
        slot: UiSlotId(7),
        window: window_id(window),
        why: DroppedWhy::NoLongerApplies,
    };
    assert_eq!(applied.dropped, [dropped(1), dropped(2), dropped(3)]);
    assert_eq!(applied.declarations.diffs_of(UiSlotId(7)).count(), 0);
}

#[test]
fn a_declaration_drops_its_slot_s_window_diffs_and_reset_every_slot() {
    let d = declared(vec![
        declare(0, 7, 1, Some(plain())),
        declare(1, 8, 1, Some(plain())),
    ]);
    let d = declared_after(
        &d,
        vec![
            patch(0, 7, 1, Some(1), set_title("one")),
            patch(1, 8, 1, Some(1), set_title("one")),
        ],
    );
    let again = declared_after(&d, vec![declare(0, 7, 2, Some(plain()))]);
    assert_eq!(again.diffs_of(UiSlotId(7)).count(), 0);
    assert_eq!(again.diffs_of(UiSlotId(8)).count(), 1);
    let reset = declared_after(&d, vec![UiChange::Reset, declare(1, 9, 1, Some(plain()))]);
    assert_eq!(slot_ids(&reset), [(9, 1)]);
    assert_eq!(reset.diffs_of(UiSlotId(8)).count(), 0);
    let gone = d.without_window(window_id(1));
    assert_eq!(gone.diffs_of(UiSlotId(7)).count(), 0);
    assert_eq!(gone.diffs_of(UiSlotId(8)).count(), 0);
}

#[test]
fn a_batch_past_the_whole_budget_is_refused_whole() {
    // 8 slots of 4096 nodes: 32,768, the budget; a ninth node past it.
    let full: Vec<UiChange> = (0..8).map(|n| declare(n, n, 1, Some(wide(4096)))).collect();
    let d = declared(full);
    let styled = |index, window| {
        let style = UiSetStyle {
            id: id(3),
            state: UiStyleState::Base,
            style: Some(UiStyle::default()),
        };
        patch(index, 0, 1, window, vec![UiOp::SetStyle(style)])
    };
    let applied = run(
        &d,
        vec![
            declare(0, 100, 1, Some(chain(1))),
            styled(1, None),
            answering(styled(2, Some(1)), 10),
        ],
    );
    assert_eq!(
        applied.refused,
        [
            refusal(0, 100, UiRefusal::Budget("nodes")),
            refusal(1, 0, UiRefusal::Budget("nodes")),
            refusal(2, 0, UiRefusal::Budget("nodes")),
        ]
    );
    assert_eq!(applied.patched, [], "no window has a diff of it");
    assert!(!applied.answers[0].applied);
    assert_eq!(applied.refused[0].reason, Some(DeclarationRefusal::Budget));
    assert_eq!(applied.declarations, d);
    // A batch that forgets as much as it adds stays in the budget.
    let swapped = run(
        &d,
        vec![declare(0, 0, 2, None), declare(1, 100, 1, Some(chain(1)))],
    );
    assert_eq!(swapped.refused, []);
}

/// A batch's reset is no UI command and is never refused: a batch past the budget keeps the
/// declarations after its reset, not the ones before the batch (ADR-022 decision 15).
#[test]
fn a_batch_past_the_whole_budget_keeps_its_reset() {
    let full: Vec<UiChange> = (0..8).map(|n| declare(n, n, 1, Some(wide(4096)))).collect();
    let d = declared(full.clone());
    let mut changes = vec![UiChange::Reset];
    changes.extend(full);
    changes.push(declare(8, 100, 1, Some(chain(1))));
    let applied = run(&d, changes);
    assert_eq!(applied.refused.len(), 9);
    assert!(
        applied
            .refused
            .iter()
            .all(|r| r.reason == Some(DeclarationRefusal::Budget))
    );
    assert_eq!(applied.declarations, UiDeclarations::default());
}

// --- The whole budget, row by row (4.11; CP-M6-1's C1-2). ---

/// `full`, declared in slots 0.., is taken at the budget's row `row`; one more slot of
/// `one_more` passes it and is refused (BUDGET, the declarations as they were), and is taken
/// alone.
fn a_budget_row_holds(full: Vec<UiDecoration>, one_more: UiDecoration, row: &'static str) {
    let changes = full
        .into_iter()
        .enumerate()
        .map(|(n, d)| declare(n as u32, n as u32, 1, Some(d)))
        .collect();
    let at_budget = declared(changes);
    let slot = 1000;
    let past = run(
        &at_budget,
        vec![declare(0, slot, 1, Some(one_more.clone()))],
    );
    assert_eq!(
        past.refused,
        [refusal(0, slot, UiRefusal::Budget(row))],
        "one more past the budget of {row}"
    );
    assert_eq!(past.refused[0].reason, Some(DeclarationRefusal::Budget));
    assert_eq!(
        past.refused[0].detail,
        format!("past the whole budget of {row}"),
        "the detail the policy logs names the row"
    );
    assert_eq!(past.declarations, at_budget, "the declarations stay");
    let alone = run(
        &UiDeclarations::default(),
        vec![declare(0, slot, 1, Some(one_more))],
    );
    assert_eq!(alone.refused, [], "the one more alone is taken");
}

/// `count` nodes under `plain`'s root, ids from 10, each as `node` makes it.
fn with_nodes(count: u32, node: impl Fn(UiNodeId) -> UiNode) -> UiDecoration {
    let mut d = plain();
    d.root.children.extend((0..count).map(|n| node(id(10 + n))));
    d
}

/// 16 slots of 64 KiB of text: 1 MiB, the budget; a byte more past it.
#[test]
fn budget_text_is_16_slots_of_64_kib() {
    let slot = || with_nodes(16, |n| text(n.0, &"a".repeat(limits::MAX_LITERAL)));
    assert_eq!(
        check(slot()).expect("taken").counts.text,
        limits::MAX_SLOT_TEXT
    );
    a_budget_row_holds(
        (0..16).map(|_| slot()).collect(),
        with(text(4, "a")),
        "text",
    );
}

/// Tracks of one trigger move different properties: 16 tracks of one segment each.
fn sixteen_tracks(segments: usize) -> Vec<UiTrack> {
    let triggers = [
        UiTrigger::Appear,
        UiTrigger::HoverEnter,
        UiTrigger::HoverLeave,
        UiTrigger::Press,
        UiTrigger::Release,
        UiTrigger::FocusGain,
        UiTrigger::FocusLoss,
        UiTrigger::Click,
    ];
    let segments = |value: UiMotionValue| (0..segments).map(|_| segment(value, 0, 1)).collect();
    triggers
        .iter()
        .flat_map(|&t| {
            [
                track(t, segments(opacity(1.0)), None),
                track(t, segments(UiMotionValue::Rotation(1.0)), None),
            ]
        })
        .collect()
}

fn moving_nodes(count: u32, segments: usize) -> UiDecoration {
    with_nodes(count, |n| UiNode {
        motion: Some(UiMotion {
            tracks: sixteen_tracks(segments),
        }),
        ..UiNode::new(n)
    })
}

/// One track of one segment.
fn one_track() -> UiDecoration {
    moving(vec![track(
        UiTrigger::Click,
        vec![segment(opacity(1.0), 0, 1)],
        None,
    )])
}

/// 4 slots of 4096 tracks: 16,384, the budget; a track more past it.
#[test]
fn budget_tracks_is_16384() {
    let slot = || moving_nodes(256, 1);
    assert_eq!(check(slot()).expect("taken").counts.tracks, 4096);
    a_budget_row_holds((0..4).map(|_| slot()).collect(), one_track(), "tracks");
}

/// 2048 tracks of 32 segments: 65,536, the budget; a segment more past it.
#[test]
fn budget_segments_is_65536() {
    let slot = || moving_nodes(64, 32);
    assert_eq!(check(slot()).expect("taken").counts.segments, 32_768);
    a_budget_row_holds((0..2).map(|_| slot()).collect(), one_track(), "segments");
}

fn cased_nodes(count: u32, cases: usize) -> UiDecoration {
    with_nodes(count, |n| UiNode {
        cases: (0..cases)
            .map(|_| UiCase {
                when: UiMask::of([0]),
                style: UiStyle::default(),
            })
            .collect(),
        ..UiNode::new(n)
    })
}

/// 2 slots of 2048 nodes of 16 cases: 65,536, the budget; a case more past it.
#[test]
fn budget_cases_is_65536() {
    let slot = || cased_nodes(2048, 16);
    assert_eq!(check(slot()).expect("taken").counts.cases, 32_768);
    a_budget_row_holds((0..2).map(|_| slot()).collect(), cased_nodes(1, 1), "cases");
}

fn painted_nodes(count: u32) -> UiDecoration {
    with_nodes(count, |n| UiNode {
        style: Some(gradient(None, vec![stop(0.0), stop(1.0)])),
        ..UiNode::new(n)
    })
}

/// 2 slots of 2048 nodes of Aero paint: 4096, the budget; a node more past it.
#[test]
fn budget_aero_nodes_is_4096() {
    let slot = || painted_nodes(2048);
    assert_eq!(check(slot()).expect("taken").counts.aero_nodes, 2048);
    a_budget_row_holds(
        (0..2).map(|_| slot()).collect(),
        painted_nodes(1),
        "nodes with rich paint",
    );
}

/// The bindings' budget is the slots' caps: 64 slots of 256 bindings, 16,384, are taken, and
/// a 65th slot is past the slots' cap (INVALID) before it is past the budget.
#[test]
fn budget_bindings_is_64_slots_of_256() {
    let slot = || {
        with_nodes(64, |n| UiNode {
            bindings: TARGETS[..4]
                .iter()
                .map(|&t| binding(t, Vec::new()))
                .collect(),
            ..UiNode::new(n)
        })
    };
    let full = declared((0..64).map(|n| declare(n, n, 1, Some(slot()))).collect());
    assert_eq!(full.counts().bindings, limits::BUDGET.bindings);
    let past = run(&full, vec![declare(0, 1000, 1, Some(bound(Vec::new())))]);
    assert_eq!(
        past.refused,
        [refusal(
            0,
            1000,
            UiRefusal::Invalid(InvalidUi::TooManySlots)
        )]
    );
}

// --- Images (m6-stage3-freeze 1.3, 4's sample 10). ---

fn image(width: u32, height: u32, scale120: u32, extra: usize) -> DeclareImage {
    DeclareImage {
        key: vec![0; 32],
        width,
        height,
        scale120,
        rgba: vec![0; (width * height * 4) as usize + extra],
    }
}

#[test]
fn an_image_is_1_to_256_square_at_1_to_4_with_its_pixels() {
    assert_eq!(check_image(&image(2, 2, 180, 0)), Ok(()));
    assert_eq!(check_image(&image(256, 1, 120, 0)), Ok(()));
    assert_eq!(check_image(&image(1, 1, 480, 0)), Ok(()));
    assert_eq!(
        check_image(&image(0, 1, 120, 0)),
        Err(InvalidImage::Size(0, 1))
    );
    assert_eq!(
        check_image(&image(257, 1, 120, 0)),
        Err(InvalidImage::Size(257, 1))
    );
    assert_eq!(
        check_image(&image(1, 1, 119, 0)),
        Err(InvalidImage::Scale(119))
    );
    assert_eq!(
        check_image(&image(1, 1, 481, 0)),
        Err(InvalidImage::Scale(481))
    );
    assert_eq!(
        check_image(&image(2, 2, 180, 1)),
        Err(InvalidImage::Pixels { have: 17, want: 16 })
    );
    let short_key = DeclareImage {
        key: vec![0; 31],
        ..image(1, 1, 120, 0)
    };
    assert_eq!(check_image(&short_key), Err(InvalidImage::KeyLength(31)));
    let told = InvalidImage::Scale(119).told();
    assert_eq!(
        (told.kind, told.index, told.reason),
        (DeclarationKind::Image, 0, Some(DeclarationRefusal::Invalid))
    );
}

#[test]
fn the_budget_is_4_11_s() {
    assert_eq!(
        limits::BUDGET,
        UiCounts {
            nodes: 32_768,
            text: 1 << 20,
            tracks: 16_384,
            segments: 65_536,
            cases: 65_536,
            bindings: 16_384,
            aero_nodes: 4096,
        }
    );
}
