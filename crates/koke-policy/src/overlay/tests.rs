// SPDX-License-Identifier: GPL-3.0-or-later
use std::time::Duration;

use super::{CheckedOverlay, DEFAULT_TIME, MAX_MARGIN, MAX_TIME, OverlayRefusal, check};
use crate::contract::ui::{
    UiAnimation, UiBackdrop, UiBindTarget, UiBinding, UiContent, UiFill, UiInputComponent,
    UiInteraction, UiLength, UiMotion, UiMotionValue, UiNode, UiNodeId, UiRole, UiSegment,
    UiShaderFill, UiSpring, UiStyle, UiText, UiTrack, UiTrigger, UiVec2,
};
use crate::contract::{
    DeclarationKind, DeclarationRefusal, Overlay, OverlayAnchor, OverlayId, PolicyOutputId,
    ResizeEdges,
};
use crate::ui::InvalidUi;
use crate::ui::limits::{MAX_LITERAL, MAX_OVERLAY_NODES, MAX_SLOT_TEXT};

const KEY: [u8; 32] = [7; 32];

fn known(key: &[u8]) -> bool {
    key == KEY
}

fn sized(width: Option<UiLength>, height: Option<UiLength>) -> UiNode {
    UiNode {
        style: Some(UiStyle {
            width,
            height,
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    }
}

fn root() -> UiNode {
    sized(Some(UiLength::Px(240.0)), Some(UiLength::Px(56.4)))
}

fn overlay(tree: UiNode) -> Overlay {
    Overlay {
        tree,
        output: Some(PolicyOutputId(2)),
        anchor: OverlayAnchor::Bottom,
        margin: UiVec2 { x: 0.0, y: 48.0 },
        duration_ms: 800,
    }
}

fn checked(overlay: Overlay) -> CheckedOverlay {
    check(overlay, &known).expect("an overlay kokeWM takes")
}

fn refused(tree: UiNode) -> OverlayRefusal {
    check(overlay(tree), &known).expect_err("refused")
}

/// A root with one child, which `change` makes.
fn with_child(change: impl FnOnce(&mut UiNode)) -> UiNode {
    let mut child = UiNode::new(UiNodeId(2));
    change(&mut child);
    UiNode {
        children: vec![child],
        ..root()
    }
}

#[test]
fn an_overlay_keeps_its_place_and_has_its_root_s_size() {
    let taken = checked(overlay(root()));
    assert_eq!(taken.size, (240, 56));
    assert_eq!(taken.output, Some(PolicyOutputId(2)));
    assert_eq!(taken.anchor, OverlayAnchor::Bottom);
    assert_eq!(taken.margin, UiVec2 { x: 0.0, y: 48.0 });
    assert_eq!(taken.time, Duration::from_millis(800));
}

/// No overlay stays: a time left out is kokeWM's own, and one past the longest is cut.
#[test]
fn an_overlay_s_time_is_always_bounded() {
    let time = |duration_ms| {
        checked(Overlay {
            duration_ms,
            ..overlay(root())
        })
        .time
    };
    assert_eq!(time(0), DEFAULT_TIME);
    assert_eq!(time(1), Duration::from_millis(1));
    assert_eq!(time(u32::MAX), MAX_TIME);
}

#[test]
fn a_root_without_a_size_in_px_within_the_bounds_is_refused() {
    let px = |px| Some(UiLength::Px(px));
    for tree in [
        UiNode::new(UiNodeId(1)),
        sized(px(100.0), None),
        sized(Some(UiLength::Fraction(1.0)), px(10.0)),
        sized(px(641.0), px(10.0)),
        sized(px(10.0), px(0.0)),
        sized(px(10.0), px(0.4)),
    ] {
        assert_eq!(refused(tree), OverlayRefusal::Size);
    }
    assert_eq!(checked(overlay(sized(px(640.0), px(1.0)))).size, (640, 1));
}

/// An overlay takes no input, has no window and is drawn over no backdrop: a tree that asks
/// for one of them is refused, not drawn otherwise than it says.
#[test]
fn a_tree_that_needs_a_window_an_input_or_a_backdrop_is_refused() {
    let styled = |style| with_child(|n| n.style = Some(style));
    let bound = UiBinding {
        source: UiInteraction::Pointer,
        component: UiInputComponent::X,
        target: UiBindTarget::OffsetX,
        stages: Vec::new(),
        mix_to: 0,
        chase: None,
        spin_back: None,
        spin_back_ms_per_degree: 0.0,
    };
    let track = |trigger| UiMotion {
        tracks: vec![UiTrack {
            trigger,
            segments: vec![UiSegment {
                delay_ms: 0,
                duration_ms: 100,
                curve: None,
                value: UiMotionValue::Opacity(1.0),
            }],
            repeat: None,
        }],
    };
    let refusals = [
        (
            "a role or resize edges",
            with_child(|n| n.role = Some(UiRole::Close)),
        ),
        (
            "a role or resize edges",
            with_child(|n| n.edges = Some(ResizeEdges::default())),
        ),
        (
            "a client area",
            with_child(|n| n.content = UiContent::ClientArea),
        ),
        (
            "a window's app icon",
            with_child(|n| n.content = UiContent::WindowAppIcon),
        ),
        (
            "a window's title or app id",
            with_child(|n| n.content = UiContent::Text(UiText::WindowTitle)),
        ),
        (
            "a window's title or app id",
            with_child(|n| n.content = UiContent::Text(UiText::WindowAppId)),
        ),
        (
            "a hover or pressed style",
            with_child(|n| n.hover = Some(UiStyle::default())),
        ),
        (
            "a hover or pressed style",
            with_child(|n| n.pressed = Some(UiStyle::default())),
        ),
        (
            "a binding",
            with_child(|n| n.bindings = vec![bound.clone()]),
        ),
        (
            "a track of another trigger than APPEAR",
            with_child(|n| n.motion = Some(track(UiTrigger::Click))),
        ),
        (
            "a backdrop",
            styled(UiStyle {
                backdrop: Some(UiBackdrop {
                    blur_radius: 8.0,
                    saturation: None,
                    tint: 0,
                    under_client: None,
                }),
                ..UiStyle::default()
            }),
        ),
        (
            "a shader fill",
            styled(UiStyle {
                fill: Some(UiFill::Shader(shader_fill())),
                ..UiStyle::default()
            }),
        ),
    ];
    for (why, tree) in refusals {
        assert_eq!(
            refused(tree),
            OverlayRefusal::Tree(InvalidUi::NoOverlayTree(why)),
            "{why}"
        );
    }
    let appears = with_child(|n| {
        n.motion = Some(track(UiTrigger::Appear));
        n.animation = Some(UiAnimation::Spring(UiSpring {
            response: 0.3,
            damping_fraction: 1.0,
        }));
        n.content = UiContent::Text(UiText::Literal("42".into()));
    });
    assert_eq!(checked(overlay(appears.clone())).tree, {
        let mut tree = appears;
        tree.style = root().style;
        tree
    });
}

#[test]
fn a_tree_past_the_nodes_of_an_overlay_is_refused() {
    let nodes = |count: usize| UiNode {
        children: (1..count)
            .map(|n| UiNode::new(UiNodeId(n as u32 + 1)))
            .collect(),
        ..root()
    };
    checked(overlay(nodes(MAX_OVERLAY_NODES)));
    assert_eq!(
        refused(nodes(MAX_OVERLAY_NODES + 1)),
        OverlayRefusal::Tree(InvalidUi::NoOverlayTree("too many nodes"))
    );
}

#[test]
fn a_margin_is_clamped_and_one_that_is_not_finite_is_refused() {
    let at = |x, y| {
        check(
            Overlay {
                margin: UiVec2 { x, y },
                ..overlay(root())
            },
            &known,
        )
    };
    let far = at(-1e9, 1e9).expect("clamped");
    assert_eq!(
        far.margin,
        UiVec2 {
            x: -MAX_MARGIN,
            y: MAX_MARGIN
        }
    );
    assert_eq!(at(f32::NAN, 0.0), Err(OverlayRefusal::Margin));
    assert_eq!(at(0.0, f32::INFINITY), Err(OverlayRefusal::Margin));
}

/// The refusals the host acts on: an image it has to send again, by its key, and an overlay
/// past the ones shown at once or read of a batch.
#[test]
fn a_refusal_names_the_overlay_and_what_is_missing() {
    let image = |key: Vec<u8>| with_child(|n| n.content = UiContent::ImageKey(key));
    checked(overlay(image(KEY.to_vec())));
    assert_eq!(refused(image(vec![1; 5])), OverlayRefusal::KeyLength(5));
    let told = refused(image(vec![1; 32])).told(3, OverlayId(9));
    assert_eq!(told.kind, DeclarationKind::Overlay);
    assert_eq!((told.index, told.declared_id), (3, Some(9)));
    assert_eq!(told.reason, Some(DeclarationRefusal::UnknownImage));
    assert_eq!(told.image, vec![1; 32]);
    for past in [OverlayRefusal::TooMany, OverlayRefusal::PastBatch] {
        let told = past.told(0, OverlayId(5));
        assert_eq!(told.reason, Some(DeclarationRefusal::Budget), "{past}");
    }
}

fn shader_fill() -> UiShaderFill {
    UiShaderFill {
        key: vec![2; 32],
        params: Vec::new(),
        animated: false,
    }
}

#[test]
fn an_overlay_s_texts_are_bounded_together() {
    let text = |n: usize| UiNode {
        content: UiContent::Text(UiText::Literal("x".repeat(MAX_LITERAL))),
        ..UiNode::new(UiNodeId(n as u32 + 2))
    };
    let texts = |count: usize| UiNode {
        children: (0..count).map(text).collect(),
        ..root()
    };
    let most = MAX_SLOT_TEXT / MAX_LITERAL;
    checked(overlay(texts(most)));
    assert_eq!(
        refused(texts(most + 1)),
        OverlayRefusal::Tree(InvalidUi::SlotTextTooLong(MAX_SLOT_TEXT + MAX_LITERAL))
    );
}
