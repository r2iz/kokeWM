// SPDX-License-Identifier: GPL-3.0-or-later
//! Strategies for version 3's messages: the UI tree, the images and the taskbar's requests,
//! with finite numbers (and the parts of versions 4 and 5 in them: shader fills, text shadows,
//! their animation and binding, the angle, and a binding's chase and spin back).

use koke_policy::contract::ui::{
    UiAlign, UiAnchor, UiAnimation, UiAtom, UiBackdrop, UiBindTarget, UiBinding, UiBlend, UiCase,
    UiClamp, UiContent, UiDecoration, UiDirection, UiEdges, UiEventKind, UiFill, UiFit,
    UiFontFamily, UiGenericFamily, UiGradient, UiGradientShape, UiIcon, UiImageFill,
    UiInputComponent, UiInsert, UiInsets, UiInsetsCase, UiInteraction, UiJustify, UiLength, UiMap,
    UiMask, UiMatchField, UiMatchKind, UiMatcher, UiMotion, UiMotionValue, UiNode, UiNodeId, UiOp,
    UiOrigin, UiOverflow, UiProperty, UiPropertyAnimation, UiRadial, UiRebuildInputs, UiRole,
    UiRubber, UiSegment, UiSetInsets, UiSetMotion, UiSetStyle, UiSetText, UiShaderFill, UiShadow,
    UiSlotKind, UiSpring, UiStage, UiStateAtom, UiStateSpace, UiStop, UiStyle, UiStyleState,
    UiText, UiTextAlign, UiTextShadow, UiTrack, UiTrigger, UiVec2,
};
use koke_policy::contract::{
    DeclareImage, FullscreenAction, ToplevelAction, ToplevelRequest, UiDeclare, UiEvent, UiPatch,
    UiSlotId, UiStateNotice, WindowMatch, WindowRole,
};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;

use super::{animation_spec, curve, output_id, text, window_id};

pub fn number() -> impl Strategy<Value = f32> {
    prop_oneof![Just(0.0f32), -1e4f32..1e4f32]
}

fn color() -> impl Strategy<Value = u32> {
    any::<u32>()
}

fn bytes() -> impl Strategy<Value = Vec<u8>> {
    vec(any::<u8>(), 0..40)
}

fn vec2() -> impl Strategy<Value = UiVec2> {
    (number(), number()).prop_map(|(x, y)| UiVec2 { x, y })
}

fn origin() -> impl Strategy<Value = UiOrigin> {
    (number(), number()).prop_map(|(x, y)| UiOrigin { x, y })
}

fn edges() -> impl Strategy<Value = UiEdges> {
    (number(), number(), number(), number()).prop_map(|(top, right, bottom, left)| UiEdges {
        top,
        right,
        bottom,
        left,
    })
}

pub fn insets() -> impl Strategy<Value = UiInsets> {
    (any::<u32>(), any::<u32>(), any::<u32>(), any::<u32>()).prop_map(
        |(top, right, bottom, left)| UiInsets {
            top,
            right,
            bottom,
            left,
        },
    )
}

fn length() -> impl Strategy<Value = UiLength> {
    prop_oneof![
        Just(UiLength::Auto),
        number().prop_map(UiLength::Px),
        number().prop_map(UiLength::Fraction),
    ]
}

fn blend() -> impl Strategy<Value = UiBlend> {
    prop_oneof![
        Just(UiBlend::Normal),
        Just(UiBlend::Add),
        Just(UiBlend::Screen),
        Just(UiBlend::Multiply),
    ]
}

fn fill() -> BoxedStrategy<UiFill> {
    let shape = prop_oneof![
        number().prop_map(UiGradientShape::LinearDegrees),
        (option::of(origin()), number())
            .prop_map(|(center, radius)| UiGradientShape::Radial(UiRadial { center, radius })),
    ];
    let stop = (number(), color()).prop_map(|(offset, color)| UiStop { offset, color });
    let anchor = prop_oneof![
        Just(UiAnchor::Node),
        Just(UiAnchor::Window),
        Just(UiAnchor::Screen)
    ];
    let fit = prop_oneof![Just(UiFit::Stretch), Just(UiFit::Tile), Just(UiFit::Cover)];
    prop_oneof![
        color().prop_map(UiFill::Solid),
        (option::of(shape), vec(stop, 0..4))
            .prop_map(|(shape, stops)| UiFill::Gradient(UiGradient { shape, stops })),
        (
            bytes(),
            option::of(anchor),
            option::of(fit),
            option::of(number())
        )
            .prop_map(
                |(image_key, anchor, fit, opacity)| UiFill::Image(UiImageFill {
                    image_key,
                    anchor,
                    fit,
                    opacity,
                })
            ),
        (bytes(), vec(number(), 0..4), any::<bool>()).prop_map(|(key, params, animated)| {
            UiFill::Shader(UiShaderFill {
                key,
                params,
                animated,
            })
        }),
    ]
    .boxed()
}

fn shadow() -> impl Strategy<Value = UiShadow> {
    (
        color(),
        number(),
        number(),
        number(),
        number(),
        option::of(blend()),
    )
        .prop_map(
            |(color, radius, offset_x, offset_y, spread, blend)| UiShadow {
                color,
                radius,
                offset_x,
                offset_y,
                spread,
                blend,
            },
        )
}

fn text_shadow() -> impl Strategy<Value = UiTextShadow> {
    (
        color(),
        number(),
        number(),
        number(),
        number(),
        option::of(blend()),
    )
        .prop_map(
            |(color, radius, offset_x, offset_y, spread, blend)| UiTextShadow {
                color,
                radius,
                offset_x,
                offset_y,
                spread,
                blend,
            },
        )
}

fn backdrop() -> impl Strategy<Value = UiBackdrop> {
    (
        number(),
        option::of(number()),
        color(),
        option::of(any::<bool>()),
    )
        .prop_map(|(blur_radius, saturation, tint, under_client)| UiBackdrop {
            blur_radius,
            saturation,
            tint,
            under_client,
        })
}

pub fn style() -> BoxedStrategy<UiStyle> {
    let direction = prop_oneof![Just(UiDirection::Row), Just(UiDirection::Column)];
    let align = prop_oneof![
        Just(UiAlign::Start),
        Just(UiAlign::Center),
        Just(UiAlign::End),
        Just(UiAlign::Stretch),
    ];
    let justify = prop_oneof![
        Just(UiJustify::Start),
        Just(UiJustify::Center),
        Just(UiJustify::End),
        Just(UiJustify::SpaceBetween),
        Just(UiJustify::SpaceAround),
        Just(UiJustify::SpaceEvenly),
    ];
    let family = prop_oneof![
        prop_oneof![
            Just(UiGenericFamily::SansSerif),
            Just(UiGenericFamily::Serif),
            Just(UiGenericFamily::Monospace),
        ]
        .prop_map(UiFontFamily::Generic),
        text().prop_map(UiFontFamily::Name),
    ];
    let text_align = prop_oneof![
        Just(UiTextAlign::Start),
        Just(UiTextAlign::Center),
        Just(UiTextAlign::End),
    ];
    let overflow = prop_oneof![Just(UiOverflow::Clip), Just(UiOverflow::Ellipsis)];
    let layout = (
        (
            option::of(direction),
            option::of(align),
            option::of(justify),
            option::of(number()),
            option::of(edges()),
            option::of(edges()),
        ),
        (
            option::of(length()),
            option::of(length()),
            option::of(length()),
            option::of(length()),
            option::of(length()),
            option::of(length()),
        ),
        (option::of(number()), option::of(number())),
    );
    let look = (
        option::of(number()),
        option::of(color()),
        option::of(number()),
        option::of(number()),
    );
    let font = (
        option::of(family),
        option::of(number()),
        option::of(any::<u32>()),
        option::of(color()),
        option::of(text_align),
        option::of(overflow),
        option::of(vec(text_shadow(), 0..3)),
    );
    let transform = (
        option::of(vec2()),
        option::of(vec2()),
        option::of(number()),
        option::of(origin()),
    );
    let aero = (
        option::of(fill()),
        option::of(backdrop()),
        option::of(vec(shadow(), 0..3)),
        option::of(blend()),
    );
    (layout, look, font, transform, aero)
        .prop_map(
            |(
                (
                    (direction, align_items, justify_content, gap, padding, margin),
                    (width, height, min_width, min_height, max_width, max_height),
                    (grow, shrink),
                ),
                (border_width, border_color, corner_radius, opacity),
                (font_family, font_size, font_weight, color, text_align, overflow, text_shadows),
                (offset, scale, rotation, origin),
                (fill, backdrop, shadows, blend),
            )| UiStyle {
                direction,
                align_items,
                justify_content,
                gap,
                padding,
                margin,
                width,
                height,
                min_width,
                min_height,
                max_width,
                max_height,
                grow,
                shrink,
                border_width,
                border_color,
                corner_radius,
                opacity,
                font_family,
                font_size,
                font_weight,
                color,
                text_align,
                overflow,
                text_shadows,
                offset,
                scale,
                rotation,
                origin,
                fill,
                backdrop,
                shadows,
                blend,
            },
        )
        .boxed()
}

fn mask() -> impl Strategy<Value = UiMask> {
    vec(any::<u8>(), 0..33).prop_map(|bits| UiMask { bits })
}

fn atom() -> BoxedStrategy<UiAtom> {
    let state = prop_oneof![
        Just(UiStateAtom::Hovered),
        Just(UiStateAtom::Pressed),
        Just(UiStateAtom::Focused),
        Just(UiStateAtom::Maximized),
        Just(UiStateAtom::Fullscreen),
        Just(UiStateAtom::SnappedLeft),
        Just(UiStateAtom::SnappedRight),
        Just(UiStateAtom::SnappedTop),
        Just(UiStateAtom::SnappedBottom),
        Just(UiStateAtom::Moving),
        Just(UiStateAtom::Resizing),
        Just(UiStateAtom::Urgent),
        Just(UiStateAtom::Xwayland),
        Just(UiStateAtom::Captured),
        Just(UiStateAtom::HasIcon),
    ];
    let field = prop_oneof![Just(UiMatchField::Title), Just(UiMatchField::AppId)];
    let kind = prop_oneof![
        Just(UiMatchKind::Exact),
        Just(UiMatchKind::Prefix),
        Just(UiMatchKind::Glob),
    ];
    prop_oneof![
        state.prop_map(UiAtom::State),
        (field, kind, text()).prop_map(|(field, kind, pattern)| UiAtom::Matcher(UiMatcher {
            field,
            kind,
            pattern,
        })),
    ]
    .boxed()
}

fn insets_case() -> impl Strategy<Value = UiInsetsCase> {
    (mask(), insets()).prop_map(|(when, insets)| UiInsetsCase { when, insets })
}

fn trigger() -> impl Strategy<Value = UiTrigger> {
    prop_oneof![
        Just(UiTrigger::Appear),
        Just(UiTrigger::HoverEnter),
        Just(UiTrigger::HoverLeave),
        Just(UiTrigger::Press),
        Just(UiTrigger::Release),
        Just(UiTrigger::FocusGain),
        Just(UiTrigger::FocusLoss),
        Just(UiTrigger::Click),
    ]
}

pub fn motion() -> BoxedStrategy<UiMotion> {
    let value = prop_oneof![
        vec2().prop_map(UiMotionValue::Offset),
        vec2().prop_map(UiMotionValue::Scale),
        number().prop_map(UiMotionValue::Rotation),
        number().prop_map(UiMotionValue::Opacity),
        color().prop_map(UiMotionValue::Tint),
    ];
    let segment = (any::<u32>(), any::<u32>(), value, option::of(curve())).prop_map(
        |(delay_ms, duration_ms, value, curve)| UiSegment {
            delay_ms,
            duration_ms,
            value,
            curve,
        },
    );
    let track = (trigger(), vec(segment, 0..3), option::of(any::<u32>())).prop_map(
        |(trigger, segments, repeat)| UiTrack {
            trigger,
            segments,
            repeat,
        },
    );
    vec(track, 0..3)
        .prop_map(|tracks| UiMotion { tracks })
        .boxed()
}

pub fn animation() -> BoxedStrategy<UiAnimation> {
    prop_oneof![
        Just(UiAnimation::None),
        (number(), number()).prop_map(|(response, damping_fraction)| UiAnimation::Spring(
            UiSpring {
                response,
                damping_fraction,
            }
        )),
        animation_spec().prop_map(UiAnimation::Timed),
    ]
    .boxed()
}

fn property() -> impl Strategy<Value = UiProperty> {
    prop_oneof![
        Just(UiProperty::Fill),
        Just(UiProperty::Border),
        Just(UiProperty::Color),
        Just(UiProperty::Opacity),
        Just(UiProperty::CornerRadius),
        Just(UiProperty::Shadows),
        Just(UiProperty::Transform),
        Just(UiProperty::Backdrop),
        Just(UiProperty::Layout),
        Just(UiProperty::TextShadows),
    ]
}

fn binding() -> BoxedStrategy<UiBinding> {
    let target = prop_oneof![
        Just(UiBindTarget::OffsetX),
        Just(UiBindTarget::OffsetY),
        Just(UiBindTarget::Scale),
        Just(UiBindTarget::ScaleX),
        Just(UiBindTarget::ScaleY),
        Just(UiBindTarget::Rotation),
        Just(UiBindTarget::Opacity),
        Just(UiBindTarget::FillMix),
        Just(UiBindTarget::ColorMix),
        Just(UiBindTarget::ShadowMix),
        Just(UiBindTarget::TextShadowMix),
    ];
    let source = prop_oneof![
        Just(UiInteraction::Pointer),
        Just(UiInteraction::Press),
        Just(UiInteraction::WindowDrag),
        Just(UiInteraction::WindowResize),
    ];
    let component = prop_oneof![
        Just(UiInputComponent::X),
        Just(UiInputComponent::Y),
        Just(UiInputComponent::Length),
        Just(UiInputComponent::VelocityX),
        Just(UiInputComponent::VelocityY),
        Just(UiInputComponent::Speed),
        Just(UiInputComponent::Angle),
    ];
    (
        (target, source, component, vec(stage(), 0..3), color()),
        (
            option::of(animation()),
            option::of(animation_spec()),
            number(),
        ),
    )
        .prop_map(
            |(
                (target, source, component, stages, mix_to),
                (chase, spin_back, spin_back_ms_per_degree),
            )| UiBinding {
                target,
                source,
                component,
                stages,
                mix_to,
                chase,
                spin_back,
                spin_back_ms_per_degree,
            },
        )
        .boxed()
}

pub fn stage() -> BoxedStrategy<UiStage> {
    prop_oneof![
        (number(), number(), number(), number()).prop_map(|(in0, in1, out0, out1)| {
            UiStage::Map(UiMap {
                in0,
                in1,
                out0,
                out1,
            })
        }),
        (number(), number()).prop_map(|(min, max)| UiStage::Clamp(UiClamp { min, max })),
        (number(), number(), number()).prop_map(|(min, max, range)| UiStage::Rubber(UiRubber {
            min,
            max,
            range
        })),
    ]
    .boxed()
}

fn ui_text() -> impl Strategy<Value = UiText> {
    prop_oneof![
        text().prop_map(UiText::Literal),
        Just(UiText::WindowTitle),
        Just(UiText::WindowAppId),
    ]
}

fn content() -> impl Strategy<Value = UiContent> {
    let icon = prop_oneof![
        Just(UiIcon::Close),
        Just(UiIcon::Maximize),
        Just(UiIcon::Restore),
        Just(UiIcon::Minimize),
    ];
    prop_oneof![
        Just(UiContent::Box),
        ui_text().prop_map(UiContent::Text),
        bytes().prop_map(UiContent::ImageKey),
        Just(UiContent::ClientArea),
        icon.prop_map(UiContent::Icon),
        Just(UiContent::WindowAppIcon),
    ]
}

fn role() -> impl Strategy<Value = UiRole> {
    prop_oneof![
        Just(UiRole::Close),
        Just(UiRole::Maximize),
        Just(UiRole::Minimize),
        Just(UiRole::Move),
        Just(UiRole::ResizeEdge),
        Just(UiRole::Title),
        Just(UiRole::Custom),
    ]
}

/// A node without children.
fn leaf() -> BoxedStrategy<UiNode> {
    let edges = (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(top, bottom, left, right)| koke_policy::contract::ResizeEdges {
            top,
            bottom,
            left,
            right,
        },
    );
    let case = (mask(), style()).prop_map(|(when, style)| UiCase { when, style });
    let property_animation =
        (property(), animation()).prop_map(|(property, animation)| UiPropertyAnimation {
            property,
            animation,
        });
    (
        (
            any::<u32>(),
            option::of(role()),
            option::of(edges),
            content(),
        ),
        (
            option::of(style()),
            option::of(style()),
            option::of(style()),
            option::of(any::<u32>()),
        ),
        (
            option::of(motion()),
            vec(case, 0..2),
            option::of(mask()),
            option::of(animation()),
            vec(property_animation, 0..2),
            vec(binding(), 0..2),
        ),
    )
        .prop_map(
            |(
                (id, role, edges, content),
                (style, hover, pressed, edge_band),
                (motion, cases, present, animation, animations, bindings),
            )| UiNode {
                id: UiNodeId(id),
                role,
                edges,
                children: Vec::new(),
                content,
                style,
                hover,
                pressed,
                edge_band,
                motion,
                cases,
                present,
                animation,
                animations,
                bindings,
            },
        )
        .boxed()
}

pub fn node() -> BoxedStrategy<UiNode> {
    leaf()
        .prop_recursive(3, 8, 3, |inner| {
            (leaf(), vec(inner, 0..3)).prop_map(|(node, children)| UiNode { children, ..node })
        })
        .boxed()
}

pub fn decoration() -> BoxedStrategy<UiDecoration> {
    let role = prop_oneof![Just(WindowRole::Normal), Just(WindowRole::Dialog)];
    let window_match =
        (text(), vec(role, 0..2)).prop_map(|(app_id, roles)| WindowMatch { app_id, roles });
    let rebuild =
        (vec(atom(), 0..2), any::<bool>(), any::<bool>()).prop_map(|(atoms, title, app_id)| {
            UiRebuildInputs {
                atoms,
                title,
                app_id,
            }
        });
    (
        option::of(window_match),
        option::of(insets()),
        node(),
        option::of(vec(atom(), 0..3).prop_map(|atoms| UiStateSpace { atoms })),
        vec(insets_case(), 0..2),
        any::<bool>(),
        option::of(rebuild),
    )
        .prop_map(
            |(window_match, insets, root, space, insets_cases, default_package, rebuild_on)| {
                UiDecoration {
                    window_match,
                    insets,
                    root,
                    space,
                    insets_cases,
                    default_package,
                    rebuild_on,
                }
            },
        )
        .boxed()
}

pub fn declare() -> BoxedStrategy<UiDeclare> {
    (
        any::<u32>(),
        option::of(decoration().prop_map(UiSlotKind::Decoration)),
        any::<u32>(),
    )
        .prop_map(|(slot, kind, revision)| UiDeclare {
            slot: UiSlotId(slot),
            kind,
            revision,
        })
        .boxed()
}

fn op() -> BoxedStrategy<UiOp> {
    let state = prop_oneof![
        Just(UiStyleState::Base),
        Just(UiStyleState::Hover),
        Just(UiStyleState::Pressed),
    ];
    let node_id = any::<u32>().prop_map(UiNodeId);
    prop_oneof![
        node().prop_map(UiOp::Replace),
        (node_id.clone(), any::<u32>(), node()).prop_map(|(parent, index, node)| UiOp::Insert(
            UiInsert {
                parent,
                index,
                node,
            }
        )),
        node_id.clone().prop_map(UiOp::Remove),
        (node_id.clone(), state, option::of(style()))
            .prop_map(|(id, state, style)| UiOp::SetStyle(UiSetStyle { id, state, style })),
        (node_id.clone(), ui_text()).prop_map(|(id, text)| UiOp::SetText(UiSetText { id, text })),
        (insets(), vec(insets_case(), 0..2))
            .prop_map(|(insets, cases)| UiOp::SetInsets(UiSetInsets { insets, cases })),
        (node_id, option::of(motion()))
            .prop_map(|(id, motion)| UiOp::SetMotion(UiSetMotion { id, motion })),
        leaf().prop_map(UiOp::UpdateNode),
    ]
    .boxed()
}

pub fn patch() -> BoxedStrategy<UiPatch> {
    (
        any::<u32>(),
        vec(op(), 0..3),
        option::of(window_id()),
        any::<u32>(),
        option::of(any::<u32>()),
    )
        .prop_map(|(slot, ops, window, revision, rebuild_id)| UiPatch {
            slot: UiSlotId(slot),
            ops,
            window,
            revision,
            rebuild_id,
        })
        .boxed()
}

pub fn ui_event() -> impl Strategy<Value = UiEvent> {
    (
        any::<u32>(),
        window_id(),
        any::<u32>(),
        any::<u32>(),
        any::<u32>(),
    )
        .prop_map(|(slot, window, node, button, revision)| UiEvent {
            slot: UiSlotId(slot),
            window,
            node: UiNodeId(node),
            kind: UiEventKind::Click,
            button,
            revision,
        })
}

pub fn state_notice() -> impl Strategy<Value = UiStateNotice> {
    (
        any::<u32>(),
        window_id(),
        vec(any::<bool>(), 0..4),
        any::<u32>(),
        any::<u32>(),
    )
        .prop_map(
            |(slot, window, atoms, revision, rebuild_id)| UiStateNotice {
                slot: UiSlotId(slot),
                window,
                atoms,
                revision,
                rebuild_id,
            },
        )
}

pub fn toplevel_request() -> impl Strategy<Value = ToplevelRequest> {
    let action = prop_oneof![
        Just(ToplevelAction::Activate),
        Just(ToplevelAction::Close),
        any::<bool>().prop_map(ToplevelAction::SetMinimized),
        any::<bool>().prop_map(ToplevelAction::SetMaximized),
        (any::<bool>(), option::of(output_id())).prop_map(|(fullscreen, output)| {
            ToplevelAction::SetFullscreen(FullscreenAction { fullscreen, output })
        }),
    ];
    (window_id(), action).prop_map(|(id, action)| ToplevelRequest { id, action })
}

pub fn declare_image() -> impl Strategy<Value = DeclareImage> {
    (bytes(), any::<u32>(), any::<u32>(), any::<u32>(), bytes()).prop_map(
        |(key, width, height, scale120, rgba)| DeclareImage {
            key,
            width,
            height,
            scale120,
            rgba,
        },
    )
}
