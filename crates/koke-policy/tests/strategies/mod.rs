// SPDX-License-Identifier: GPL-3.0-or-later
//! Strategies for every message of the contract, with finite numbers (NaN != NaN), shared by
//! the tests of the wire and of the world's changes.
// Each test crate uses its own part of them.
#![allow(dead_code)]

use koke_policy::contract::{
    ActivateGroupReply, ActivationSource, ActivationToken, AnimationRule, AnimationSpec,
    AnimationTrigger, Answer, BindingAction, BindingDecl, BindingFlags, BindingRefusal, CallbackId,
    ChangeReason, Command, CubicBezier, CursorDecl, CursorForm, CursorId, CursorLive, CursorLook,
    CursorScope, Curve, DeclarationKind, DeclareCursor, DecorationMode, Effect, EffectParams,
    Event, FractionRect, FromPolicy, GridCell, GroupDecl, GroupId, GroupSwitchCause, HeadIdentity,
    Hello, Home, HoverCause, InteractiveKind, ManageHints, ManageReply, OutputInfo, OwnerKind,
    Point, PolicyOutputId, PolicyWindowId, Rect, RefusedBinding, RefusedDeclaration, Reply,
    Request, RequestKind, ResizeEdges, SessionEvent, Size, SlideParams, SnapEdge, SnapResult,
    SnapTrigger, SnapZone, SnapZoneId, Spring, SqueezimizeParams, TiledEdges, ToPolicy,
    WindowAction, WindowInfo, WindowMatch, WindowRole, WindowState, World, WorldDelta, ZoomParams,
};
pub mod effect;
pub mod overview;
pub mod shader;
pub mod simulation;
pub mod ui;

use koke_policy::contract::ui::UiVec2;
use koke_policy::contract::{DeclarationRefusal, EffectId, UiLimits, UiSlotId};
use koke_policy::contract::{Overlay, OverlayAnchor, OverlayId, PolicyMessage, ShowOverlay};
use proptest::collection::{btree_set, vec};
use proptest::option;
use proptest::prelude::*;

pub fn coord() -> impl Strategy<Value = f64> {
    prop_oneof![Just(0.0), -1e7..1e7f64]
}

pub fn text() -> impl Strategy<Value = String> {
    "\\PC{0,8}"
}

pub fn window_id() -> impl Strategy<Value = PolicyWindowId> {
    (any::<u32>(), any::<u32>())
        .prop_map(|(index, generation)| PolicyWindowId { index, generation })
}

pub fn output_id() -> impl Strategy<Value = PolicyOutputId> {
    any::<u32>().prop_map(PolicyOutputId)
}

pub fn callback_id() -> impl Strategy<Value = CallbackId> {
    any::<u32>().prop_map(CallbackId)
}

pub fn group_id() -> impl Strategy<Value = GroupId> {
    any::<u32>().prop_map(GroupId)
}

pub fn rect() -> impl Strategy<Value = Rect> {
    (coord(), coord(), coord(), coord()).prop_map(|(x, y, width, height)| Rect {
        x,
        y,
        width,
        height,
    })
}

pub fn size() -> impl Strategy<Value = Size> {
    (coord(), coord()).prop_map(|(width, height)| Size { width, height })
}

pub fn point() -> impl Strategy<Value = Point> {
    (coord(), coord()).prop_map(|(x, y)| Point { x, y })
}

pub fn head() -> impl Strategy<Value = HeadIdentity> {
    (text(), text(), text(), text()).prop_map(|(make, model, serial, connector)| HeadIdentity {
        make,
        model,
        serial,
        connector,
    })
}

pub fn output_info() -> BoxedStrategy<OutputInfo> {
    (
        output_id(),
        head(),
        rect(),
        rect(),
        coord(),
        any::<bool>(),
        option::of(group_id()),
    )
        .prop_map(
            |(id, identity, rect, usable, scale, powered, active_group)| OutputInfo {
                id,
                identity,
                rect,
                usable,
                scale,
                powered,
                active_group,
            },
        )
        .boxed()
}

pub fn window_state() -> impl Strategy<Value = WindowState> {
    prop_oneof![
        Just(WindowState::Normal),
        Just(WindowState::Maximized),
        Just(WindowState::Fullscreen),
    ]
}

/// What a client says of its toplevel by version 7's protocols: whether it is a modal dialog,
/// its tag and its description.
fn said_of_toplevel() -> impl Strategy<Value = (bool, String, String)> {
    (any::<bool>(), text(), text())
}

/// A window with id `id`.
pub fn window_info_of(id: PolicyWindowId) -> BoxedStrategy<WindowInfo> {
    (
        (text(), text(), rect(), option::of(output_id())),
        (
            window_state(),
            any::<bool>(),
            any::<bool>(),
            option::of(window_id()),
            option::of((head(), rect()).prop_map(|(head, rect)| Home { head, rect })),
            text(),
            option::of(group_id()),
        ),
        said_of_toplevel(),
    )
        .prop_map(
            move |(
                (app_id, title, rect, output),
                (state, minimized, hidden_by_policy, parent, home, tag, group),
                (modal, toplevel_tag, toplevel_description),
            )| WindowInfo {
                id,
                app_id,
                title,
                rect,
                output,
                state,
                minimized,
                hidden_by_policy,
                parent,
                home,
                tag,
                group,
                modal,
                toplevel_tag,
                toplevel_description,
            },
        )
        .boxed()
}

pub fn window_info() -> impl Strategy<Value = WindowInfo> {
    window_id().prop_flat_map(window_info_of)
}

pub fn owner_kind() -> impl Strategy<Value = OwnerKind> {
    prop_oneof![
        Just(OwnerKind::None),
        Just(OwnerKind::Window),
        Just(OwnerKind::Popup),
        Just(OwnerKind::Layer),
        Just(OwnerKind::Lock),
    ]
}

pub fn group_decl() -> BoxedStrategy<GroupDecl> {
    (
        group_id(),
        text(),
        option::of(head()),
        option::of((any::<u32>(), any::<u32>()).prop_map(|(column, row)| GridCell { column, row })),
    )
        .prop_map(|(id, name, output, cell)| GroupDecl {
            id,
            name,
            output,
            cell,
        })
        .boxed()
}

pub fn world() -> BoxedStrategy<World> {
    (
        any::<u64>(),
        vec(output_info(), 0..3),
        vec(window_info(), 0..3),
        vec(window_id(), 0..4),
        option::of(window_id()),
        owner_kind(),
        option::of(point()),
        vec(group_decl(), 0..3),
    )
        .prop_map(
            |(
                serial,
                outputs,
                windows,
                stack,
                window_focus,
                keyboard_owner_kind,
                pointer,
                groups,
            )| World {
                serial,
                outputs,
                windows,
                stack,
                window_focus,
                keyboard_owner_kind,
                pointer,
                groups,
            },
        )
        .boxed()
}

/// A world of version 2 as kokeWM makes one: windows of distinct ids, in their order, and no
/// pointer. Ids come from a small range, so that two worlds share windows.
pub fn world_v2() -> BoxedStrategy<World> {
    let ids = btree_set((0u32..6, 0u32..2), 0..5).prop_map(|ids| {
        ids.into_iter()
            .map(|(index, generation)| PolicyWindowId { index, generation })
            .collect::<Vec<_>>()
    });
    let windows = ids.prop_flat_map(|ids| ids.into_iter().map(window_info_of).collect::<Vec<_>>());
    (
        any::<u64>(),
        vec(output_info(), 0..3),
        windows,
        vec((0u32..6, 0u32..2), 0..4),
        option::of((0u32..6, 0u32..2)),
        owner_kind(),
        vec(group_decl(), 0..3),
    )
        .prop_map(
            |(serial, outputs, windows, stack, focus, keyboard_owner_kind, groups)| {
                let id = |(index, generation)| PolicyWindowId { index, generation };
                World {
                    serial,
                    outputs,
                    windows,
                    stack: stack.into_iter().map(id).collect(),
                    window_focus: focus.map(id),
                    keyboard_owner_kind,
                    pointer: None,
                    groups,
                }
            },
        )
        .boxed()
}

pub fn world_delta() -> BoxedStrategy<WorldDelta> {
    (
        (any::<u64>(), any::<u64>()),
        vec(window_info(), 0..3),
        vec(window_id(), 0..3),
        option::of(vec(output_info(), 0..3)),
        option::of(vec(window_id(), 0..3)),
        option::of(option::of(window_id())),
        option::of(owner_kind()),
        option::of(vec(group_decl(), 0..3)),
    )
        .prop_map(
            |(
                (serial, base),
                windows,
                removed,
                outputs,
                stack,
                window_focus,
                keyboard_owner,
                groups,
            )| WorldDelta {
                serial,
                base,
                windows,
                removed,
                outputs,
                stack,
                window_focus,
                keyboard_owner,
                groups,
            },
        )
        .boxed()
}

pub fn effect() -> impl Strategy<Value = Effect> {
    prop_oneof![
        Just(Effect::Unspecified),
        Just(Effect::None),
        Just(Effect::Fade),
        Just(Effect::Zoom),
        Just(Effect::Zap),
        Just(Effect::Squeezimize),
        Just(Effect::Slide),
        Just(Effect::Crossfade),
    ]
}

pub fn curve() -> BoxedStrategy<Curve> {
    prop_oneof![
        (coord(), coord(), coord()).prop_map(|(stiffness, damping, mass)| Curve::Spring(Spring {
            stiffness,
            damping,
            mass,
        })),
        (coord(), coord(), coord(), coord())
            .prop_map(|(x1, y1, x2, y2)| Curve::Bezier(CubicBezier { x1, y1, x2, y2 })),
        vec(-1e3f32..1e3, 0..5).prop_map(Curve::Lut),
    ]
    .boxed()
}

pub fn effect_params() -> BoxedStrategy<EffectParams> {
    prop_oneof![
        coord().prop_map(|from_scale| EffectParams::Zoom(ZoomParams { from_scale })),
        any::<u32>().prop_map(|gap_px| EffectParams::Slide(SlideParams { gap_px })),
        option::of(rect())
            .prop_map(|target| EffectParams::Squeezimize(SqueezimizeParams { target })),
    ]
    .boxed()
}

pub fn animation_spec() -> BoxedStrategy<AnimationSpec> {
    (
        effect(),
        any::<u32>(),
        option::of(curve()),
        option::of(effect_params()),
    )
        .prop_map(|(effect, duration_ms, curve, params)| AnimationSpec {
            effect,
            duration_ms,
            curve,
            params,
            user_effect: None,
        })
        .boxed()
}

/// A spec of version 4: one that may name a declared effect.
pub fn animation_spec_4() -> BoxedStrategy<AnimationSpec> {
    (animation_spec(), option::of(any::<u32>()))
        .prop_map(|(spec, id)| AnimationSpec {
            user_effect: id.map(EffectId),
            ..spec
        })
        .boxed()
}

pub fn transition() -> impl Strategy<Value = Option<AnimationSpec>> {
    option::of(animation_spec_4())
}

pub fn animation_rule() -> BoxedStrategy<AnimationRule> {
    let trigger = prop_oneof![
        Just(AnimationTrigger::Close),
        Just(AnimationTrigger::Minimize),
        Just(AnimationTrigger::State),
        Just(AnimationTrigger::Open),
        Just(AnimationTrigger::GroupSwitch),
        Just(AnimationTrigger::Restore),
    ];
    let role = prop_oneof![Just(WindowRole::Normal), Just(WindowRole::Dialog)];
    let window_match =
        (text(), vec(role, 0..3)).prop_map(|(app_id, roles)| WindowMatch { app_id, roles });
    (trigger, option::of(window_match), animation_spec_4())
        .prop_map(|(trigger, window_match, spec)| AnimationRule {
            trigger,
            window_match,
            spec,
        })
        .boxed()
}

pub fn snap_zone() -> BoxedStrategy<SnapZone> {
    let edge = prop_oneof![
        Just(SnapEdge::Top),
        Just(SnapEdge::Bottom),
        Just(SnapEdge::Left),
        Just(SnapEdge::Right),
        Just(SnapEdge::TopLeft),
        Just(SnapEdge::TopRight),
        Just(SnapEdge::BottomLeft),
        Just(SnapEdge::BottomRight),
    ];
    let trigger =
        (edge, coord(), coord(), any::<bool>()).prop_map(|(edge, depth, corner, inner_edges)| {
            SnapTrigger {
                edge,
                depth,
                corner,
                inner_edges,
            }
        });
    let result = prop_oneof![
        Just(SnapResult::Maximize),
        (coord(), coord(), coord(), coord()).prop_map(|(x, y, width, height)| {
            SnapResult::Rect(FractionRect {
                x,
                y,
                width,
                height,
            })
        }),
    ];
    (
        any::<u32>().prop_map(SnapZoneId),
        vec(head(), 0..2),
        trigger,
        result,
        transition(),
    )
        .prop_map(|(id, outputs, trigger, result, transition)| SnapZone {
            id,
            outputs,
            trigger,
            result,
            transition,
        })
        .boxed()
}

pub fn event() -> BoxedStrategy<Event> {
    let reason = prop_oneof![
        Just(ChangeReason::Client),
        Just(ChangeReason::Policy),
        Just(ChangeReason::Interactive),
        Just(ChangeReason::Rehomed),
    ];
    let edges = (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(top, bottom, left, right)| ResizeEdges {
            top,
            bottom,
            left,
            right,
        },
    );
    let kind = prop_oneof![
        Just(InteractiveKind::Move),
        edges.prop_map(InteractiveKind::Resize),
    ];
    let declaration_kind = prop_oneof![
        Just(DeclarationKind::AnimationRule),
        Just(DeclarationKind::SnapZone),
        Just(DeclarationKind::Group),
        Just(DeclarationKind::Image),
        Just(DeclarationKind::Ui),
        Just(DeclarationKind::Cursor),
        Just(DeclarationKind::Effect),
        Just(DeclarationKind::Simulation),
        Just(DeclarationKind::SimulationRule),
        Just(DeclarationKind::Overview),
        Just(DeclarationKind::Shader),
        Just(DeclarationKind::Overlay),
    ];
    let refusal = prop_oneof![
        Just(DeclarationRefusal::Invalid),
        Just(DeclarationRefusal::Budget),
        Just(DeclarationRefusal::UnknownImage),
        Just(DeclarationRefusal::Stale),
        Just(DeclarationRefusal::UnknownEffect),
        Just(DeclarationRefusal::UnknownShader),
    ];
    let refused_declaration = (
        (declaration_kind, any::<u32>(), text()),
        (
            option::of(refusal),
            vec(any::<u8>(), 0..33),
            option::of(any::<u32>().prop_map(UiSlotId)),
            option::of(any::<u32>()),
            vec(any::<u8>(), 0..33),
        ),
    )
        .prop_map(
            |((kind, index, detail), (reason, image, slot, declared_id, shader))| {
                RefusedDeclaration {
                    kind,
                    index,
                    detail,
                    reason,
                    image,
                    slot,
                    declared_id,
                    shader,
                }
            },
        );
    prop_oneof![
        window_info().prop_map(Event::WindowMapped),
        window_id().prop_map(Event::WindowUnmapped),
        (
            window_info(),
            reason,
            option::of(any::<u32>().prop_map(SnapZoneId)),
            option::of(overview::mode_id()),
        )
            .prop_map(|(info, reason, snap_zone, overview)| Event::WindowChanged {
                info,
                reason,
                snap_zone,
                overview,
            }),
        (window_id(), rect()).prop_map(|(id, rect)| Event::GeometryTaken { id, rect }),
        option::of(window_id()).prop_map(Event::FocusChanged),
        vec(output_info(), 0..3).prop_map(Event::OutputsChanged),
        (window_id(), kind, option::of(point()))
            .prop_map(|(id, kind, pointer)| { Event::InteractiveStarted { id, kind, pointer } }),
        Just(Event::ModifiersReleased),
        prop_oneof![Just(SessionEvent::Locked), Just(SessionEvent::Unlocked)]
            .prop_map(Event::Session),
        vec(refused_binding(), 0..3).prop_map(Event::BindingsRefused),
        vec(refused_declaration, 0..3).prop_map(Event::DeclarationsRefused),
        any::<u64>().prop_map(|seq| Event::AnswerDropped { seq }),
        vec(vec(any::<u8>(), 0..33), 0..3).prop_map(|keys| Event::ImagesEvicted { keys }),
        ui::ui_event().prop_map(Event::Ui),
        ui::state_notice().prop_map(Event::UiState),
        overview::custom().prop_map(Event::OverviewCustom),
        shader::shader_rejected().prop_map(Event::ShaderRejected),
        (
            option::of(window_id()),
            prop_oneof![
                Just(HoverCause::Motion),
                Just(HoverCause::Scene),
                Just(HoverCause::MotionUnfocused),
            ],
            point(),
        )
            .prop_map(|(window, cause, pointer)| Event::PointerHover {
                window,
                cause,
                pointer,
            }),
        option::of(window_id()).prop_map(Event::Bell),
        (text(), text()).prop_map(|(name, body)| Event::Message(PolicyMessage { name, body })),
    ]
    .boxed()
}

pub fn refused_binding() -> impl Strategy<Value = RefusedBinding> {
    let reason = prop_oneof![
        Just(BindingRefusal::Unreadable),
        Just(BindingRefusal::Emergency),
        Just(BindingRefusal::Configured),
        Just(BindingRefusal::Duplicate),
        Just(BindingRefusal::InputMethodKey),
    ];
    (text(), reason, text()).prop_map(|(spec, reason, detail)| RefusedBinding {
        spec,
        reason,
        detail,
    })
}

pub fn request() -> BoxedStrategy<Request> {
    let hints = (
        (text(), text(), option::of(window_id())),
        (option::of(size()), option::of(size()), option::of(size())),
        window_state(),
        said_of_toplevel(),
    )
        .prop_map(
            |(
                (app_id, title, parent),
                (size, min_size, max_size),
                requested,
                (modal, toplevel_tag, toplevel_description),
            )| ManageHints {
                app_id,
                title,
                parent,
                size,
                min_size,
                max_size,
                requested,
                modal,
                toplevel_tag,
                toplevel_description,
            },
        );
    let source = prop_oneof![
        Just(ActivationSource::Client),
        Just(ActivationSource::Overview),
        Just(ActivationSource::Switcher),
    ];
    let cause = prop_oneof![
        Just(GroupSwitchCause::Expo),
        Just(GroupSwitchCause::Cube),
        Just(GroupSwitchCause::ExtWorkspace),
        Just(GroupSwitchCause::Builtin),
    ];
    let kind = prop_oneof![
        (window_id(), hints, option::of(point()))
            .prop_map(|(id, hints, pointer)| RequestKind::Manage { id, hints, pointer }),
        (callback_id(), option::of(point()))
            .prop_map(|(callback, pointer)| RequestKind::Binding { callback, pointer }),
        (
            window_id(),
            option::of(
                (any::<bool>(), any::<bool>()).prop_map(|(from_focused, from_press)| {
                    ActivationToken {
                        from_focused,
                        from_press,
                    }
                })
            ),
            option::of(source)
        )
            .prop_flat_map(|(id, token, source)| {
                option::of(overview::mode_id()).prop_map(move |mode| RequestKind::Activate {
                    id,
                    token: token.clone(),
                    source,
                    mode,
                })
            }),
        (
            output_id(),
            group_id(),
            cause,
            option::of(overview::mode_id())
        )
            .prop_map(|(output, group, cause, mode)| RequestKind::ActivateGroup {
                output,
                group,
                cause,
                mode,
            }),
        ui::toplevel_request().prop_map(RequestKind::Toplevel),
    ];
    (any::<u64>(), any::<u32>(), kind)
        .prop_map(|(seq, budget_ms, kind)| Request {
            seq,
            budget_ms,
            kind,
        })
        .boxed()
}

pub fn window_action() -> impl Strategy<Value = WindowAction> {
    prop_oneof![
        Just(WindowAction::Close),
        Just(WindowAction::Raise),
        Just(WindowAction::Lower),
        window_state().prop_map(WindowAction::SetState),
        any::<bool>().prop_map(WindowAction::SetMinimized),
    ]
}

pub fn binding_decl() -> impl Strategy<Value = BindingDecl> {
    let action = prop_oneof![
        window_action().prop_map(BindingAction::Focused),
        callback_id().prop_map(BindingAction::Callback),
    ];
    let flags = (any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(repeat, when_locked, when_inhibited)| BindingFlags {
            repeat,
            when_locked,
            when_inhibited,
        },
    );
    (text(), action, flags).prop_map(|(spec, action, flags)| BindingDecl {
        spec,
        action,
        flags,
    })
}

/// A decoration cursor (version 3's, with version 5's live).
pub fn cursor() -> BoxedStrategy<DeclareCursor> {
    let look = prop_oneof![
        vec(any::<u8>(), 0..33).prop_map(CursorLook::Image),
        ui::node().prop_map(|root| CursorLook::Tree(Box::new(root))),
    ];
    let role = prop_oneof![Just(WindowRole::Normal), Just(WindowRole::Dialog)];
    let scope = prop_oneof![
        Just(CursorScope::Everywhere),
        (text(), vec(role, 0..3))
            .prop_map(|(app_id, roles)| CursorScope::Windows(WindowMatch { app_id, roles })),
        (any::<u32>(), any::<u32>()).prop_map(|(slot, node)| {
            CursorScope::Hover(koke_policy::contract::UiNodeRef {
                slot: UiSlotId(slot),
                node: koke_policy::contract::ui::UiNodeId(node),
            })
        }),
    ];
    let form = prop_oneof![Just(CursorForm::Replace), Just(CursorForm::Decorate)];
    let decl = (
        look,
        point(),
        scope,
        form,
        coord(),
        option::of(any::<u32>().prop_map(|buttons| CursorLive { buttons })),
    )
        .prop_map(
            |(look, hotspot, scope, form, brightness, live)| CursorDecl {
                look,
                hotspot,
                scope,
                form,
                brightness,
                live,
            },
        );
    (any::<u32>(), option::of(decl))
        .prop_map(|(id, cursor)| DeclareCursor {
            id: CursorId(id),
            cursor,
        })
        .boxed()
}

pub fn command() -> BoxedStrategy<Command> {
    prop_oneof![
        (window_id(), rect(), transition()).prop_map(|(id, rect, transition)| Command::Place {
            id,
            rect,
            transition
        }),
        point().prop_map(Command::WarpCursor),
        (window_id(), tiled_edges()).prop_map(|(id, edges)| Command::SetTiled { id, edges }),
        window_id().prop_map(|id| Command::Focus { id }),
        window_id().prop_map(|id| Command::Raise { id }),
        window_id().prop_map(|id| Command::Lower { id }),
        (window_id(), any::<bool>()).prop_map(|(id, visible)| Command::SetVisible { id, visible }),
        (window_id(), window_state(), transition()).prop_map(|(id, state, transition)| {
            Command::SetState {
                id,
                state,
                transition,
            }
        }),
        (window_id(), any::<bool>(), transition()).prop_map(|(id, minimized, transition)| {
            Command::SetMinimized {
                id,
                minimized,
                transition,
            }
        }),
        window_id().prop_map(|id| Command::Close { id }),
        window_id().prop_map(|id| Command::CancelInteractive { id }),
        vec(text(), 0..3).prop_map(|argv| Command::Spawn { argv }),
        vec(binding_decl(), 0..3).prop_map(Command::SetBindings),
        (window_id(), text()).prop_map(|(id, tag)| Command::SetTag { id, tag }),
        Just(Command::ResetDeclarations),
        vec(animation_rule(), 0..3).prop_map(Command::SetAnimationRules),
        vec(snap_zone(), 0..3).prop_map(Command::DeclareSnapZones),
        vec(group_decl(), 0..3).prop_map(Command::DeclareGroups),
        (window_id(), option::of(group_id()))
            .prop_map(|(id, group)| Command::SetGroup { id, group }),
        (output_id(), group_id(), transition()).prop_map(|(output, group, transition)| {
            Command::ActivateGroup {
                output,
                group,
                transition,
            }
        }),
        ui::declare().prop_map(|declare| Command::UiDeclare(Box::new(declare))),
        ui::patch().prop_map(Command::UiPatch),
        cursor().prop_map(|declare| Command::DeclareCursor(Box::new(declare))),
        effect::declare().prop_map(|declare| Command::DeclareEffect(Box::new(declare))),
        simulation::declare().prop_map(|declare| Command::DeclareSimulation(Box::new(declare))),
        simulation::rules().prop_map(Command::SetSimulationRules),
        overview::declare().prop_map(|declare| Command::DeclareOverview(Box::new(declare))),
        overview::command().prop_map(Command::Overview),
        show_overlay().prop_map(|show| Command::ShowOverlay(Box::new(show))),
    ]
    .boxed()
}

/// An overlay shown or let go (version 8).
pub fn show_overlay() -> BoxedStrategy<ShowOverlay> {
    let anchor = prop_oneof![
        Just(OverlayAnchor::Center),
        Just(OverlayAnchor::Top),
        Just(OverlayAnchor::Bottom),
        Just(OverlayAnchor::Left),
        Just(OverlayAnchor::Right),
        Just(OverlayAnchor::TopLeft),
        Just(OverlayAnchor::TopRight),
        Just(OverlayAnchor::BottomLeft),
        Just(OverlayAnchor::BottomRight),
    ];
    let margin = (-1e4_f32..1e4, -1e4_f32..1e4).prop_map(|(x, y)| UiVec2 { x, y });
    let overlay = (
        ui::node(),
        option::of(output_id()),
        anchor,
        margin,
        any::<u32>(),
    )
        .prop_map(|(tree, output, anchor, margin, duration_ms)| Overlay {
            tree,
            output,
            anchor,
            margin,
            duration_ms,
        });
    (any::<u32>(), option::of(overlay))
        .prop_map(|(id, overlay)| ShowOverlay {
            id: OverlayId(id),
            overlay,
        })
        .boxed()
}

pub fn tiled_edges() -> impl Strategy<Value = TiledEdges> {
    (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(top, bottom, left, right)| TiledEdges {
            top,
            bottom,
            left,
            right,
        },
    )
}

pub fn reply() -> BoxedStrategy<Reply> {
    let decoration = prop_oneof![Just(DecorationMode::Client), Just(DecorationMode::Server)];
    let manage = (
        (coord(), coord(), option::of(size())),
        (window_state(), any::<bool>(), decoration),
        (transition(), option::of(group_id()), tiled_edges()),
    )
        .prop_map(
            |((x, y, size), (state, focus, decoration), (open, group, tiled))| ManageReply {
                x,
                y,
                size,
                state,
                focus,
                decoration,
                open,
                group,
                tiled,
            },
        );
    prop_oneof![
        manage.prop_map(Reply::Manage),
        vec(command(), 0..3).prop_map(Reply::Commands),
        any::<bool>().prop_map(Reply::Allow),
        (any::<bool>(), transition()).prop_map(|(allow, transition)| Reply::ActivateGroup(
            ActivateGroupReply { allow, transition }
        )),
    ]
    .boxed()
}

pub fn to_policy() -> BoxedStrategy<ToPolicy> {
    prop_oneof![
        (
            any::<u32>(),
            proptest::option::of(any::<u32>()),
            proptest::option::of(effect::declaration_limits())
        )
            .prop_map(|(protocol_version, max_nodes, declaration_limits)| {
                ToPolicy::Welcome {
                    protocol_version,
                    ui_limits: max_nodes.map(|max_nodes| UiLimits { max_nodes }),
                    declaration_limits,
                }
            }),
        request().prop_map(ToPolicy::Request),
        any::<u64>().prop_map(|nonce| ToPolicy::Ping { nonce }),
        world().prop_map(ToPolicy::FullState),
        event().prop_map(ToPolicy::Event),
        world_delta().prop_map(ToPolicy::WorldDelta),
    ]
    .boxed()
}

pub fn answer() -> BoxedStrategy<Answer> {
    (any::<u64>(), reply(), vec(command(), 0..3))
        .prop_map(|(seq, reply, along)| Answer { seq, reply, along })
        .boxed()
}

pub fn from_policy() -> BoxedStrategy<FromPolicy> {
    prop_oneof![
        (any::<u32>(), text(), any::<u32>()).prop_map(
            |(protocol_version, host_name, min_version)| {
                FromPolicy::Hello(Hello {
                    protocol_version,
                    host_name,
                    min_version,
                })
            }
        ),
        answer().prop_map(FromPolicy::Answer),
        any::<u64>().prop_map(|nonce| FromPolicy::Pong { nonce }),
        vec(command(), 0..3).prop_map(FromPolicy::Commands),
        Just(FromPolicy::Resync),
        ui::declare_image().prop_map(FromPolicy::DeclareImage),
        shader::declare_shader().prop_map(FromPolicy::DeclareShader),
    ]
    .boxed()
}
