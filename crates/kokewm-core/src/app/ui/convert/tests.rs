// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::convert` (m6-plan 3.27): a declared decoration becomes koke-ui's field for
//! field, short masks hold nothing past their bytes, a spring curve is linear, and a tree
//! koke-ui refuses is told.

use koke_policy::contract::ui::{
    UiAnimation, UiAtom, UiBindTarget, UiBinding, UiCase, UiClamp, UiContent, UiDecoration,
    UiEdges, UiFill, UiInputComponent, UiInsets, UiInsetsCase, UiInteraction, UiLength, UiMask,
    UiMatchField, UiMatchKind, UiMatcher, UiMotion, UiMotionValue, UiNode, UiNodeId, UiRole,
    UiSegment, UiSpring, UiStage, UiStateAtom, UiStateSpace, UiStyle, UiText, UiTrack, UiTrigger,
    UiVec2,
};
use koke_policy::contract::{AnimationSpec, CubicBezier, Curve, Effect, ResizeEdges, Spring};
use koke_ui::{
    Animation, Atom, BindTarget, Color, Combination, Content, Edges, Fill, Insets, Length,
    MatchKind, MotionValue, NodeId, Role, Stage, StateAtom, Text, TreeError,
};

use super::{decoration, node_id, tree, ui_node_id};

fn client_area(id: u32) -> UiNode {
    UiNode {
        content: UiContent::ClientArea,
        ..UiNode::new(UiNodeId(id))
    }
}

fn declared() -> UiDecoration {
    let title = UiNode {
        role: Some(UiRole::Title),
        content: UiContent::Text(UiText::WindowTitle),
        style: Some(UiStyle {
            color: Some(0x1122_33FF),
            ..UiStyle::default()
        }),
        hover: Some(UiStyle {
            opacity: Some(0.5),
            ..UiStyle::default()
        }),
        cases: vec![UiCase {
            when: UiMask { bits: vec![0b10] },
            style: UiStyle {
                fill: Some(UiFill::Solid(0x0000_00FF)),
                ..UiStyle::default()
            },
        }],
        present: Some(UiMask::of([0, 1])),
        motion: Some(UiMotion {
            tracks: vec![UiTrack {
                trigger: UiTrigger::HoverEnter,
                segments: vec![UiSegment {
                    delay_ms: 10,
                    duration_ms: 200,
                    value: UiMotionValue::Offset(UiVec2 { x: 1.0, y: 2.0 }),
                    curve: Some(Curve::Spring(Spring {
                        stiffness: 300.0,
                        damping: 20.0,
                        mass: 1.0,
                    })),
                }],
                repeat: Some(2),
            }],
        }),
        animation: Some(UiAnimation::Timed(AnimationSpec {
            effect: Effect::Unspecified,
            duration_ms: 150,
            curve: Some(Curve::Bezier(CubicBezier {
                x1: 0.25,
                y1: 0.1,
                x2: 0.25,
                y2: 1.0,
            })),
            params: None,
            user_effect: None,
        })),
        bindings: vec![UiBinding {
            target: UiBindTarget::OffsetX,
            source: UiInteraction::Pointer,
            component: UiInputComponent::X,
            stages: vec![UiStage::Clamp(UiClamp {
                min: -4.0,
                max: 4.0,
            })],
            mix_to: 0,
            chase: None,
            spin_back: None,
            spin_back_ms_per_degree: 0.0,
        }],
        ..UiNode::new(UiNodeId(3))
    };
    let edge = UiNode {
        role: Some(UiRole::ResizeEdge),
        edges: Some(ResizeEdges {
            top: true,
            bottom: false,
            left: false,
            right: false,
        }),
        edge_band: Some(6),
        style: Some(UiStyle {
            height: Some(UiLength::Px(28.0)),
            padding: Some(UiEdges {
                top: 1.0,
                right: 2.0,
                bottom: 3.0,
                left: 4.0,
            }),
            ..UiStyle::default()
        }),
        animation: Some(UiAnimation::Spring(UiSpring {
            response: 0.3,
            damping_fraction: 0.8,
        })),
        children: vec![title],
        ..UiNode::new(UiNodeId(2))
    };
    UiDecoration {
        window_match: None,
        insets: Some(UiInsets {
            top: 28,
            right: 3,
            bottom: 3,
            left: 3,
        }),
        root: UiNode {
            children: vec![edge, client_area(4)],
            ..UiNode::new(UiNodeId(1))
        },
        space: Some(UiStateSpace {
            atoms: vec![
                UiAtom::State(UiStateAtom::Maximized),
                UiAtom::Matcher(UiMatcher {
                    field: UiMatchField::AppId,
                    kind: UiMatchKind::Glob,
                    pattern: "org.*".to_owned(),
                }),
            ],
        }),
        insets_cases: vec![UiInsetsCase {
            when: UiMask::of([1, 3]),
            insets: UiInsets::default(),
        }],
        default_package: false,
        rebuild_on: None,
    }
}

#[test]
fn a_declaration_becomes_koke_ui_s_field_for_field() {
    let d = decoration(&declared());
    assert_eq!(
        d.insets,
        Insets {
            top: 28,
            right: 3,
            bottom: 3,
            left: 3
        }
    );
    assert_eq!(d.insets_cases.len(), 1);
    assert_eq!(d.insets_cases[0].insets, Insets::default());
    assert!(d.insets_cases[0].when.holds(Combination(1)));
    assert!(d.insets_cases[0].when.holds(Combination(3)));
    assert!(!d.insets_cases[0].when.holds(Combination(2)));
    assert_eq!(d.space.atoms.len(), 2);
    assert_eq!(d.space.atoms[0], Atom::State(StateAtom::Maximized));
    let Atom::Matcher(matcher) = &d.space.atoms[1] else {
        panic!("a matcher");
    };
    assert_eq!(matcher.kind, MatchKind::Glob);
    assert_eq!(matcher.pattern, "org.*");

    let edge = &d.root.children[0];
    assert_eq!(edge.id, NodeId(2));
    assert_eq!(edge.role, Some(Role::ResizeEdge));
    assert_eq!(
        edge.edges,
        Some(Edges {
            top: true,
            bottom: false,
            left: false,
            right: false
        })
    );
    assert_eq!(edge.edge_band, Some(6));
    assert_eq!(edge.style.height, Some(Length::Px(28.0)));
    assert_eq!(edge.style.padding.map(|p| p.left), Some(4.0));
    assert!(matches!(edge.animation, Some(Animation::Spring(s)) if s.response == 0.3));

    let title = &edge.children[0];
    assert_eq!(title.content, Content::Text(Text::WindowTitle));
    assert_eq!(title.role, Some(Role::Title));
    assert_eq!(title.style.color, Some(Color(0x1122_33FF)));
    assert_eq!(title.hover.opacity, Some(0.5));
    assert_eq!(title.pressed, koke_ui::Style::default());
    assert_eq!(title.cases.len(), 1);
    assert!(title.cases[0].when.holds(Combination(1)));
    assert!(!title.cases[0].when.holds(Combination(0)));
    assert_eq!(title.cases[0].style.fill, Some(Fill::Solid(Color(0xFF))));
    assert!(title.present.is_some_and(|m| m.holds(Combination(1))));
    let track = &title.motion.as_ref().expect("tracks").tracks[0];
    assert_eq!(track.repeat, Some(2));
    assert_eq!(track.segments[0].duration_ms, 200);
    assert!(matches!(track.segments[0].value, MotionValue::Offset(v) if v.y == 2.0));
    assert_eq!(
        track.segments[0].curve,
        Some(koke_anim::Curve::Linear),
        "a spring curve is linear"
    );
    let Some(Animation::Timed { duration_ms, curve }) = &title.animation else {
        panic!("a timed animation");
    };
    assert_eq!(*duration_ms, 150);
    assert!(matches!(curve, Some(koke_anim::Curve::CubicBezier(_))));
    assert_eq!(title.bindings[0].target, BindTarget::OffsetX);
    assert_eq!(
        title.bindings[0].stages,
        [Stage::Clamp {
            min: -4.0,
            max: 4.0
        }]
    );
    assert_eq!(d.root.children[1].content, Content::ClientArea);
}

/// Judgment-log 144.4: the contract's captured state (version 5) is koke-ui's, in its place in
/// the space.
#[test]
fn a_captured_atom_is_koke_ui_s() {
    let mut declared = declared();
    declared.space = Some(UiStateSpace {
        atoms: vec![
            UiAtom::State(UiStateAtom::Maximized),
            UiAtom::State(UiStateAtom::Captured),
        ],
    });
    assert_eq!(
        decoration(&declared).space.atoms,
        [
            Atom::State(StateAtom::Maximized),
            Atom::State(StateAtom::Captured)
        ]
    );
}

#[test]
fn a_declaration_with_nothing_set_takes_koke_ui_s_defaults() {
    let d = decoration(&UiDecoration {
        window_match: None,
        insets: None,
        root: UiNode {
            children: vec![client_area(2)],
            ..UiNode::new(UiNodeId(1))
        },
        space: None,
        insets_cases: Vec::new(),
        default_package: false,
        rebuild_on: None,
    });
    assert_eq!(d.insets, Insets::default());
    assert!(d.space.atoms.is_empty());
    assert_eq!(d.root.style, koke_ui::Style::default());
    assert_eq!(d.root.present, None);
}

#[test]
fn a_tree_is_checked_and_its_refusal_told() {
    let made = tree(&declared()).expect("a valid tree");
    assert_eq!(made.len(), 4);
    let mut two = declared();
    two.root.children.push(client_area(9));
    assert_eq!(tree(&two), Err(TreeError::ClientAreas(2)));
}

#[test]
fn node_ids_go_both_ways() {
    assert_eq!(node_id(UiNodeId(7)), NodeId(7));
    assert_eq!(ui_node_id(NodeId(7)), UiNodeId(7));
}

/// J-4480 (78.4, U8F's problem 1): `under_client` is the root's alone (the contract): on any
/// other node, in any of its styles, it is dropped (warned), so the node's backdrop goes under
/// the client as one that says nothing; the root's is kept.
#[test]
fn under_client_holds_on_the_root_alone() {
    use koke_policy::contract::ui::UiBackdrop;
    let backdrop = |under: bool| UiBackdrop {
        blur_radius: 8.0,
        saturation: None,
        tint: 0x1020_3040,
        under_client: Some(under),
    };
    let with = |under: bool| UiStyle {
        backdrop: Some(backdrop(under)),
        ..UiStyle::default()
    };
    let mut d = declared();
    d.root.style = Some(with(false));
    let child = &mut d.root.children[0];
    child.style = Some(with(false));
    child.hover = Some(with(false));
    child.pressed = Some(with(true));
    child.cases = vec![UiCase {
        when: UiMask { bits: vec![0b1] },
        style: with(false),
    }];
    let d = decoration(&d);
    let under = |s: &koke_ui::Style| s.backdrop.and_then(|b| b.under_client);
    assert_eq!(under(&d.root.style), Some(false), "the root's is kept");
    let child = &d.root.children[0];
    assert_eq!(under(&child.style), None);
    assert_eq!(under(&child.hover), None);
    assert_eq!(under(&child.pressed), None);
    assert_eq!(under(&child.cases[0].style), None);
    assert_eq!(
        child.style.backdrop.map(|b| b.blur_radius),
        Some(8.0),
        "the rest of the backdrop stays"
    );
}

/// G6: a shader fill (version 4's `UiShaderFill`) becomes koke-ui's, field for field (it
/// drew nothing before G6).
#[test]
fn a_shader_fill_becomes_koke_uis() {
    use koke_policy::contract::ui::UiShaderFill;
    let mut node = UiNode::new(UiNodeId(1));
    node.style = Some(UiStyle {
        fill: Some(UiFill::Shader(UiShaderFill {
            key: vec![7; 32],
            params: vec![0.5, 1.0],
            animated: true,
        })),
        ..UiStyle::default()
    });
    let declared = UiDecoration {
        root: node,
        ..declared()
    };
    let converted = decoration(&declared);
    assert_eq!(
        converted.root.style.fill,
        Some(Fill::Shader(koke_ui::ShaderFill {
            key: vec![7; 32],
            params: vec![0.5, 1.0],
            animated: true,
        }))
    );
}

/// m8-plan 3.1 (J-8480): koke-ui's text shadow limits, which clamp and count what is made
/// here, are the contract's (koke-policy's) value for value: koke-ui mirrors them.
#[test]
fn koke_ui_s_text_shadow_limits_are_the_contract_s() {
    use koke_policy::ui::limits as contract;
    use koke_ui::limits as ui;
    assert_eq!(ui::MAX_TEXT_SHADOWS, contract::MAX_TEXT_SHADOWS);
    assert_eq!(ui::MAX_TEXT_SHADOW_RADIUS, contract::MAX_TEXT_SHADOW_RADIUS);
    assert_eq!(ui::MAX_TEXT_SHADOW_SPREAD, contract::MAX_TEXT_SHADOW_SPREAD);
    assert_eq!(ui::MAX_TEXT_SHADOW_OFFSET, contract::MAX_TEXT_SHADOW_OFFSET);
}

/// m8-plan 3.1 (W-T's T2): version 5's text shadows, their animation (`TEXT_SHADOWS`) and mix
/// (`TEXT_SHADOW_MIX`) are made as koke-ui's, one for one.
#[test]
fn text_shadows_their_animation_and_mix_are_made() {
    use koke_policy::contract::ui::{UiProperty, UiPropertyAnimation, UiTextShadow};
    let mut fifth = declared();
    let edge = &mut fifth.root.children[0];
    edge.style.as_mut().expect("a style").text_shadows = Some(vec![UiTextShadow {
        color: 0x0000_0066,
        radius: 3.0,
        offset_x: -1.0,
        offset_y: 1.0,
        spread: 0.5,
        blend: Some(koke_policy::contract::ui::UiBlend::Add),
    }]);
    edge.animations.push(UiPropertyAnimation {
        property: UiProperty::TextShadows,
        animation: UiAnimation::None,
    });
    edge.children[0].bindings.push(UiBinding {
        target: UiBindTarget::TextShadowMix,
        source: UiInteraction::Pointer,
        component: UiInputComponent::X,
        stages: Vec::new(),
        mix_to: 0xFFFF_FFFF,
        chase: None,
        spin_back: None,
        spin_back_ms_per_degree: 0.0,
    });
    let made = decoration(&fifth);
    let edge = &made.root.children[0];
    assert_eq!(
        edge.style.text_shadows,
        Some(vec![koke_ui::TextShadow {
            color: Color(0x0000_0066),
            radius: 3.0,
            offset_x: -1.0,
            offset_y: 1.0,
            spread: 0.5,
            blend: Some(koke_ui::Blend::Add),
        }])
    );
    assert_eq!(
        edge.animations.last().map(|a| a.property),
        Some(koke_ui::Property::TextShadows)
    );
    assert_eq!(
        edge.children[0].bindings.last().map(|b| b.target),
        Some(BindTarget::TextShadowMix)
    );
}

/// m8-plan 3.2 (W-C): a live cursor's binding of the angle is koke-ui's, its stages kept.
#[test]
fn a_live_cursor_s_angle_is_koke_ui_s() {
    let ring = UiNode {
        bindings: vec![UiBinding {
            target: UiBindTarget::Rotation,
            source: UiInteraction::Press,
            component: UiInputComponent::Angle,
            stages: vec![UiStage::Map(koke_policy::contract::ui::UiMap {
                in0: 0.0,
                in1: 1.0,
                out0: 90.0,
                out1: 89.0,
            })],
            mix_to: 0,
            chase: None,
            spin_back: None,
            spin_back_ms_per_degree: 0.0,
        }],
        ..UiNode::new(UiNodeId(1))
    };
    let made = super::node(&ring);
    assert_eq!(
        made.bindings,
        vec![koke_ui::Binding {
            target: BindTarget::Rotation,
            source: koke_ui::BindingSource::Press,
            component: koke_ui::InputComponent::Angle,
            stages: vec![Stage::Map {
                in0: 0.0,
                in1: 1.0,
                out0: 90.0,
                out1: 89.0,
            }],
            mix_to: Color::TRANSPARENT,
            chase: Animation::None,
            spin_back: None,
        }]
    );
}

/// judgment-log 132.3: a binding's chase is koke-ui's animation (a chase of none or none at
/// all: [`Animation::None`]), its spin back koke-ui's with its curve and milliseconds per
/// degree (the rest of the spec is not read).
#[test]
fn a_binding_s_chase_and_spin_back_are_koke_ui_s() {
    let bound = |chase, spin_back, spin_back_ms_per_degree| UiNode {
        bindings: vec![UiBinding {
            target: UiBindTarget::Rotation,
            source: UiInteraction::Press,
            component: UiInputComponent::Angle,
            stages: Vec::new(),
            mix_to: 0,
            chase,
            spin_back,
            spin_back_ms_per_degree,
        }],
        ..UiNode::new(UiNodeId(1))
    };
    let spec = AnimationSpec {
        effect: Effect::Zoom,
        duration_ms: 200,
        curve: Some(Curve::Lut(vec![0.0, 1.5, 1.0])),
        params: None,
        user_effect: None,
    };
    let made = super::node(&bound(
        Some(UiAnimation::Timed(AnimationSpec {
            duration_ms: 120,
            curve: None,
            ..spec.clone()
        })),
        Some(spec),
        0.5,
    ));
    let table = koke_anim::Lut::new(&[0.0, 1.5, 1.0]).expect("a table");
    assert_eq!(
        made.bindings[0].chase,
        Animation::Timed {
            duration_ms: 120,
            curve: None,
        }
    );
    assert_eq!(
        made.bindings[0].spin_back,
        Some(koke_ui::SpinBack {
            duration_ms: 200,
            curve: Some(koke_anim::Curve::Lut(table)),
            ms_per_degree: 0.5,
        })
    );
    let sprung = super::node(&bound(
        Some(UiAnimation::Spring(UiSpring {
            response: 0.3,
            damping_fraction: 1.0,
        })),
        None,
        0.0,
    ));
    assert_eq!(
        sprung.bindings[0].chase,
        Animation::Spring(koke_ui::SpringSpec {
            response: 0.3,
            damping_fraction: 1.0,
        })
    );
    for chase in [None, Some(UiAnimation::None)] {
        let plain = super::node(&bound(chase, None, 0.0));
        assert_eq!(
            (&plain.bindings[0].chase, &plain.bindings[0].spin_back),
            (&Animation::None, &None)
        );
    }
}

/// judgment-log J-8975: an elastic easing's table goes past 1, and koke-anim gets it so.
#[test]
fn a_table_past_one_reaches_koke_anim_unclamped() {
    let made = super::curve(&Curve::Lut(vec![0.0, 1.5, 1.0]));
    let table = koke_anim::Lut::new(&[0.0, 1.5, 1.0]).expect("a table");
    assert_eq!(made, koke_anim::Curve::Lut(table));
}
