// SPDX-License-Identifier: GPL-3.0-or-later
//! What a session of each version of the contract is sent (ADR-022 decisions 2, 5, 7, 10;
//! m4-stage2-freeze 5; m6-stage3-freeze 2; m7-stage4-freeze 2; m8-stage5-freeze 2): kokeWM
//! makes every message in the shape of its latest version, and [`outgoing`] leaves out what the
//! session's version does not have. kokeWM speaks versions 2 to 8 (k = 2, J-273: version 1's
//! sessions are refused at the handshake), and stage 6 adds only what the policy sends (two
//! commands and a field of a manage reply).
//!
//! Version 8's parts are left out of every lower session: `Event::Message`, and the refusals of
//! its overlays (which no lower session's policy can show).
//!
//! Version 7's parts are left out of every lower session: `Event::Bell`, and `modal`,
//! `toplevel_tag` and `toplevel_description` of each `WindowInfo` and of `ManageHints`. The
//! rest is:
//!
//! | What | Version 2 | Version 3 | Version 4 | Versions 5 to 8 |
//! |---|---|---|---|---|
//! | `World.pointer` (deprecated) | left out | left out | left out | left out |
//! | `Activate`'s token | only a client's | only a client's | only a client's | only a client's |
//! | `Request::Toplevel`, `Event::Ui`, `Event::UiState`, `Event::ImagesEvicted`, `Welcome.ui_limits` | not sent | sent | sent | sent |
//! | `Welcome.declaration_limits` | not sent | not sent | sent | sent |
//! | `DeclarationsRefused` | without version 3's and 4's parts, nor the refusals of their declarations | without version 4's parts (a declared id, a shader's key; its reasons as INVALID), nor the refusals of its declarations | whole | whole |
//! | `Event::OverviewCustom`, `Event::ShaderRejected` | not sent | not sent | sent | sent |
//! | `Activate.mode`, `ActivateGroupRequest.mode` | left out | left out | sent | sent |
//! | `WindowChanged.overview` | left out | left out | left out | sent |
//! | `Event::PointerHover` | not sent | not sent | not sent | sent |
//! | `ActivationToken.from_press` | left out | left out | left out | sent |

use crate::contract::{
    ActivationSource, ActivationToken, DeclarationRefusal, Event, ManageHints, RefusedDeclaration,
    Request, RequestKind, ToPolicy, WindowInfo, World, WorldDelta,
};
use crate::groups;

/// `msg` as a session of `version` (2 to 8) is sent it; `None` when that version has no such
/// message.
pub fn outgoing(msg: ToPolicy, version: u32) -> Option<ToPolicy> {
    let msg = match msg {
        ToPolicy::FullState(world) => ToPolicy::FullState(World {
            pointer: None,
            ..world
        }),
        ToPolicy::Request(request) => ToPolicy::Request(Request {
            kind: activation_of_version_2(request.kind),
            ..request
        }),
        msg => msg,
    };
    if version >= 8 {
        return Some(msg);
    }
    let msg = of_version_7(msg)?;
    if version >= 7 {
        return Some(msg);
    }
    let msg = of_version_6(msg)?;
    if version >= 5 {
        return Some(msg);
    }
    let msg = of_version_4(msg)?;
    if version >= 4 {
        return Some(msg);
    }
    let msg = of_version_3(msg)?;
    if version >= 3 {
        Some(msg)
    } else {
        of_version_2(msg)
    }
}

/// `msg` of version 7: without the user's messages, nor the refusals of overlays.
fn of_version_7(msg: ToPolicy) -> Option<ToPolicy> {
    match msg {
        ToPolicy::Event(Event::Message(_)) => None,
        ToPolicy::Event(Event::DeclarationsRefused(refused)) => refusals_of(refused, 7)
            .map(|refused| ToPolicy::Event(Event::DeclarationsRefused(refused))),
        msg => Some(msg),
    }
}

/// Those of `refused` whose declarations version `version` has; `None`: it has none of them.
fn refusals_of(refused: Vec<RefusedDeclaration>, version: u32) -> Option<Vec<RefusedDeclaration>> {
    let told = refused.len();
    let refused: Vec<_> = (refused.into_iter())
        .filter(|r| r.kind.version() <= version)
        .collect();
    (told == 0 || !refused.is_empty()).then_some(refused)
}

/// `msg` of version 6: without the bell, and without what a client says of its toplevel by
/// version 7's protocols, wherever a window is told.
fn of_version_6(msg: ToPolicy) -> Option<ToPolicy> {
    let windows = |windows: Vec<WindowInfo>| windows.into_iter().map(window_of_version_6).collect();
    Some(match msg {
        ToPolicy::FullState(world) => ToPolicy::FullState(World {
            windows: windows(world.windows),
            ..world
        }),
        ToPolicy::WorldDelta(delta) => ToPolicy::WorldDelta(WorldDelta {
            windows: windows(delta.windows),
            ..delta
        }),
        ToPolicy::Event(Event::Bell(_)) => return None,
        ToPolicy::Event(Event::WindowMapped(info)) => {
            ToPolicy::Event(Event::WindowMapped(window_of_version_6(info)))
        }
        ToPolicy::Event(Event::WindowChanged {
            info,
            reason,
            snap_zone,
            overview,
        }) => ToPolicy::Event(Event::WindowChanged {
            info: window_of_version_6(info),
            reason,
            snap_zone,
            overview,
        }),
        ToPolicy::Request(Request {
            seq,
            budget_ms,
            kind: RequestKind::Manage { id, hints, pointer },
        }) => ToPolicy::Request(Request {
            seq,
            budget_ms,
            kind: RequestKind::Manage {
                id,
                hints: ManageHints {
                    modal: false,
                    toplevel_tag: String::new(),
                    toplevel_description: String::new(),
                    ..hints
                },
                pointer,
            },
        }),
        msg => msg,
    })
}

/// Whether a session of `version` is told `a` and `b` as the same.
pub fn told_alike(a: &WindowInfo, b: &WindowInfo, version: u32) -> bool {
    if version >= 7 {
        return a == b;
    }
    let WindowInfo {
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
        modal: _,
        toplevel_tag: _,
        toplevel_description: _,
    } = a;
    *id == b.id
        && *app_id == b.app_id
        && *title == b.title
        && *rect == b.rect
        && *output == b.output
        && *state == b.state
        && *minimized == b.minimized
        && *hidden_by_policy == b.hidden_by_policy
        && *parent == b.parent
        && *home == b.home
        && *tag == b.tag
        && *group == b.group
}

fn window_of_version_6(info: WindowInfo) -> WindowInfo {
    WindowInfo {
        modal: false,
        toplevel_tag: String::new(),
        toplevel_description: String::new(),
        ..info
    }
}

/// `msg` of version 4: without the overview mode of a window's change, without the window
/// under the pointer, and without whether an activation's token was made with a click
/// (version 5's).
fn of_version_4(msg: ToPolicy) -> Option<ToPolicy> {
    Some(match msg {
        ToPolicy::Event(Event::PointerHover { .. }) => return None,
        ToPolicy::Request(request) => ToPolicy::Request(Request {
            kind: activation_of_version_4(request.kind),
            ..request
        }),
        ToPolicy::Event(Event::WindowChanged {
            info,
            reason,
            snap_zone,
            ..
        }) => ToPolicy::Event(Event::WindowChanged {
            info,
            reason,
            snap_zone,
            overview: None,
        }),
        msg => msg,
    })
}

/// `msg` of version 3: without version 4's caps, events and the overview mode of a request,
/// and its refusals without version 4's parts (and without the refusals of declarations
/// version 3 does not have).
fn of_version_3(msg: ToPolicy) -> Option<ToPolicy> {
    Some(match msg {
        ToPolicy::Event(Event::OverviewCustom(_) | Event::ShaderRejected(_)) => return None,
        ToPolicy::Request(request) => ToPolicy::Request(Request {
            kind: without_mode(request.kind),
            ..request
        }),
        ToPolicy::Welcome {
            protocol_version,
            ui_limits,
            ..
        } => ToPolicy::Welcome {
            protocol_version,
            ui_limits,
            declaration_limits: None,
        },
        ToPolicy::Event(Event::DeclarationsRefused(refused)) => {
            let told = refused.len();
            let refused: Vec<RefusedDeclaration> = refused
                .into_iter()
                .filter(|r| r.kind.version() <= 3)
                .map(|r| RefusedDeclaration {
                    reason: r.reason.map(|reason| {
                        if reason.version() <= 3 {
                            reason
                        } else {
                            DeclarationRefusal::Invalid
                        }
                    }),
                    declared_id: None,
                    shader: Vec::new(),
                    ..r
                })
                .collect();
            if refused.is_empty() && told > 0 {
                return None;
            }
            ToPolicy::Event(Event::DeclarationsRefused(refused))
        }
        msg => msg,
    })
}

/// `msg` of version 2: without version 3's requests and events, and its refusals without
/// version 3's parts (and without the refusals of declarations version 2 does not have).
fn of_version_2(msg: ToPolicy) -> Option<ToPolicy> {
    Some(match msg {
        ToPolicy::Request(Request {
            kind: RequestKind::Toplevel(_),
            ..
        })
        | ToPolicy::Event(Event::ImagesEvicted { .. } | Event::Ui(_) | Event::UiState(_)) => {
            return None;
        }
        ToPolicy::Welcome {
            protocol_version, ..
        } => ToPolicy::Welcome {
            protocol_version,
            ui_limits: None,
            declaration_limits: None,
        },
        ToPolicy::Event(Event::DeclarationsRefused(refused)) => {
            let told = refused.len();
            let refused: Vec<RefusedDeclaration> = refused
                .into_iter()
                .filter(|r| r.kind.version() <= 2)
                .map(|r| RefusedDeclaration {
                    reason: None,
                    image: Vec::new(),
                    slot: None,
                    ..r
                })
                .collect();
            if refused.is_empty() && told > 0 {
                return None;
            }
            ToPolicy::Event(Event::DeclarationsRefused(refused))
        }
        msg => msg,
    })
}

/// Whether `window`'s group hides it in `world` (m4-stage2-freeze 7.1): it is in a group
/// declared for an output there, and its output shows another group (or it is on none). A
/// window of no group, or of a group no output there is for (a group whose monitor is
/// away), is not hidden by it.
pub fn hidden_by_group(world: &World, window: &WindowInfo) -> bool {
    let Some(group) = window.group else {
        return false;
    };
    let Some(decl) = world.groups.iter().find(|g| g.id == group) else {
        return false;
    };
    if !world.outputs.iter().any(|o| groups::is_for(decl, o)) {
        return false;
    }
    let shown = window
        .output
        .and_then(|on| world.outputs.iter().find(|o| o.id == on))
        .and_then(|o| o.active_group);
    shown != Some(group)
}

/// A request to activate of version 2: the token only when a client asks.
fn activation_of_version_2(kind: RequestKind) -> RequestKind {
    match kind {
        RequestKind::Activate {
            id,
            token,
            source,
            mode,
        } => RequestKind::Activate {
            id,
            token: token.filter(|_| matches!(source, None | Some(ActivationSource::Client))),
            source,
            mode,
        },
        kind => kind,
    }
}

/// A request to activate of version 4: its token without the press (version 5's), its other
/// fact kept.
fn activation_of_version_4(kind: RequestKind) -> RequestKind {
    match kind {
        RequestKind::Activate {
            id,
            token,
            source,
            mode,
        } => RequestKind::Activate {
            id,
            token: token.map(|t| ActivationToken {
                from_press: false,
                ..t
            }),
            source,
            mode,
        },
        kind => kind,
    }
}

/// A request without the declared overview mode it came from (version 4's).
fn without_mode(kind: RequestKind) -> RequestKind {
    match kind {
        RequestKind::Activate {
            id, token, source, ..
        } => RequestKind::Activate {
            id,
            token,
            source,
            mode: None,
        },
        RequestKind::ActivateGroup {
            output,
            group,
            cause,
            ..
        } => RequestKind::ActivateGroup {
            output,
            group,
            cause,
            mode: None,
        },
        kind => kind,
    }
}

#[cfg(test)]
mod tests {
    use super::{hidden_by_group, outgoing};
    use crate::contract::ui::{UiEventKind, UiNodeId};
    use crate::contract::{
        ActivationSource, ActivationToken, CallbackId, Event, GridCell, GroupDecl, GroupId,
        HeadIdentity, InteractiveKind, ManageHints, OutputInfo, OwnerKind, Point, PolicyOutputId,
        PolicyWindowId, Rect, Request, RequestKind, ToPolicy, WindowInfo, WindowState, World,
        WorldDelta,
    };
    use crate::contract::{
        DeclarationKind, DeclarationRefusal, RefusedDeclaration, ToplevelAction, ToplevelRequest,
        UiEvent, UiLimits, UiSlotId, UiStateNotice,
    };
    use crate::contract::{GroupSwitchCause, HoverCause, OverviewCustom, OverviewModeId};
    use crate::contract::{ShaderRejected, ShaderRejection};

    /// m8-stage5-freeze 1.1, 2: the overview mode of a window's change (a send's) goes to a
    /// session of version 5 alone; a lower one is told the same change without it.
    #[test]
    fn the_overview_mode_of_a_window_s_change_goes_to_version_5_alone() {
        let changed = |overview| {
            ToPolicy::Event(Event::WindowChanged {
                info: window(1, Some(1), Some(10)),
                reason: crate::contract::ChangeReason::Interactive,
                snap_zone: None,
                overview,
            })
        };
        let sent = changed(Some(OverviewModeId(3)));
        assert_eq!(outgoing(sent.clone(), 5), Some(sent.clone()));
        for version in [2, 3, 4] {
            assert_eq!(
                outgoing(sent.clone(), version),
                Some(changed(None)),
                "version {version}"
            );
        }
    }

    /// m8-stage5-freeze 1.1, 2 (the fourth amendment, judgment-log 147): the window under the
    /// pointer goes to a session of version 5 alone; a lower one is not told it at all.
    #[test]
    fn a_pointer_hover_goes_to_version_5_alone() {
        let event = Event::PointerHover {
            window: Some(id(1)),
            cause: HoverCause::Motion,
            pointer: Point { x: 4.0, y: 2.0 },
        };
        assert_eq!(event.version(), 5);
        let hover = ToPolicy::Event(event);
        assert_eq!(outgoing(hover.clone(), 5), Some(hover.clone()));
        for version in [4, 3, 2] {
            assert_eq!(outgoing(hover.clone(), version), None, "version {version}");
        }
    }

    /// m8-stage5-freeze 1.1, 2 (the fifth amendment, judgment-log 148): whether a client's
    /// token was made with a click goes to a session of version 5 alone; a lower one is told
    /// the same activation, its token's other fact and its source kept, without it.
    #[test]
    fn a_tokens_press_goes_to_version_5_alone() {
        let activate = |from_focused, from_press| {
            request(RequestKind::Activate {
                id: id(1),
                token: Some(ActivationToken {
                    from_focused,
                    from_press,
                }),
                source: Some(ActivationSource::Client),
                mode: None,
            })
        };
        for from_focused in [true, false] {
            let clicked = activate(from_focused, true);
            assert_eq!(outgoing(clicked.clone(), 5), Some(clicked.clone()));
            for version in [4, 3, 2] {
                assert_eq!(
                    outgoing(clicked.clone(), version),
                    Some(activate(from_focused, false)),
                    "from_focused {from_focused}, version {version}"
                );
            }
        }
    }

    /// The UI's caps go to a session of version 3 or later alone (a lower version has no UI),
    /// and the caps of version 4's declarations to one of version 4 or later alone.
    #[test]
    fn the_welcome_s_caps_go_to_the_versions_that_have_them() {
        let ui = Some(UiLimits { max_nodes: 4096 });
        let welcome = ToPolicy::Welcome {
            protocol_version: 4,
            ui_limits: ui,
            declaration_limits: Some(crate::limits::announced()),
        };
        assert_eq!(outgoing(welcome.clone(), 5), Some(welcome.clone()));
        assert_eq!(outgoing(welcome.clone(), 4), Some(welcome.clone()));
        assert_eq!(
            outgoing(welcome.clone(), 3),
            Some(ToPolicy::Welcome {
                protocol_version: 4,
                ui_limits: ui,
                declaration_limits: None,
            })
        );
        for version in [1, 2] {
            assert_eq!(
                outgoing(welcome.clone(), version),
                Some(ToPolicy::Welcome {
                    protocol_version: 4,
                    ui_limits: None,
                    declaration_limits: None,
                }),
                "version {version}"
            );
        }
    }

    fn refused_of_4(kind: DeclarationKind, reason: DeclarationRefusal) -> RefusedDeclaration {
        RefusedDeclaration {
            kind,
            index: 1,
            detail: "why".into(),
            reason: Some(reason),
            image: Vec::new(),
            slot: None,
            declared_id: Some(5),
            shader: Vec::new(),
        }
    }

    /// m7-stage4-freeze 2: a session of version 3 is told no refusal of an effect, nor a
    /// declared id or version 4's reason (a rule that named an unknown effect is INVALID
    /// there); a session of version 4 is told them whole.
    #[test]
    fn refusals_go_to_version_3_without_version_4_s_parts() {
        let all = ToPolicy::Event(Event::DeclarationsRefused(vec![
            refused_of_4(DeclarationKind::Effect, DeclarationRefusal::Invalid),
            refused_of_4(
                DeclarationKind::AnimationRule,
                DeclarationRefusal::UnknownEffect,
            ),
        ]));
        assert_eq!(outgoing(all.clone(), 4), Some(all.clone()));
        assert_eq!(
            outgoing(all.clone(), 3),
            Some(ToPolicy::Event(Event::DeclarationsRefused(vec![
                RefusedDeclaration {
                    declared_id: None,
                    shader: Vec::new(),
                    ..refused_of_4(DeclarationKind::AnimationRule, DeclarationRefusal::Invalid)
                }
            ])))
        );
        let effects_only = ToPolicy::Event(Event::DeclarationsRefused(vec![refused_of_4(
            DeclarationKind::Effect,
            DeclarationRefusal::Invalid,
        )]));
        assert_eq!(outgoing(effects_only.clone(), 3), None);
        assert_eq!(outgoing(effects_only, 2), None);
    }

    /// m7-stage4-freeze 2 for wave G: a session of version 3 or 2 is told no ShaderRejected,
    /// no refusal of a DeclareShader, and no shader's key (an unknown shader is INVALID there).
    #[test]
    fn shader_messages_go_to_version_4_alone() {
        let rejected = ToPolicy::Event(Event::ShaderRejected(ShaderRejected {
            key: vec![1; 32],
            reason: ShaderRejection::Loop,
            log: "a loop is left".into(),
        }));
        assert_eq!(outgoing(rejected.clone(), 4), Some(rejected.clone()));
        assert_eq!(outgoing(rejected.clone(), 3), None);
        assert_eq!(outgoing(rejected, 2), None);

        let keyed = |kind, reason| RefusedDeclaration {
            declared_id: None,
            shader: vec![2; 32],
            ..refused_of_4(kind, reason)
        };
        let all = ToPolicy::Event(Event::DeclarationsRefused(vec![
            keyed(DeclarationKind::Shader, DeclarationRefusal::Invalid),
            keyed(DeclarationKind::Ui, DeclarationRefusal::UnknownShader),
        ]));
        assert_eq!(outgoing(all.clone(), 4), Some(all.clone()));
        assert_eq!(
            outgoing(all, 3),
            Some(ToPolicy::Event(Event::DeclarationsRefused(vec![
                RefusedDeclaration {
                    declared_id: None,
                    shader: Vec::new(),
                    ..refused_of_4(DeclarationKind::Ui, DeclarationRefusal::Invalid)
                }
            ])))
        );
        let shaders_only = ToPolicy::Event(Event::DeclarationsRefused(vec![keyed(
            DeclarationKind::Shader,
            DeclarationRefusal::Budget,
        )]));
        assert_eq!(outgoing(shaders_only.clone(), 3), None);
        assert_eq!(outgoing(shaders_only, 2), None);
    }

    fn head(connector: &str) -> HeadIdentity {
        HeadIdentity {
            make: "Maker".into(),
            model: "M".into(),
            serial: String::new(),
            connector: connector.into(),
        }
    }

    fn output(n: u32, active: Option<u32>) -> OutputInfo {
        let at = Rect {
            x: 1000.0 * f64::from(n),
            y: 0.0,
            width: 1000.0,
            height: 800.0,
        };
        OutputInfo {
            id: PolicyOutputId(n),
            identity: head(&format!("DP-{n}")),
            rect: at,
            usable: at,
            scale: 1.0,
            powered: true,
            active_group: active.map(GroupId),
        }
    }

    fn id(n: u32) -> PolicyWindowId {
        PolicyWindowId {
            index: n,
            generation: 0,
        }
    }

    fn window(n: u32, on: Option<u32>, group: Option<u32>) -> WindowInfo {
        WindowInfo {
            id: id(n),
            app_id: String::new(),
            title: String::new(),
            rect: Rect {
                x: 10.0,
                y: 10.0,
                width: 100.0,
                height: 100.0,
            },
            output: on.map(PolicyOutputId),
            state: WindowState::Normal,
            minimized: false,
            hidden_by_policy: false,
            parent: None,
            home: None,
            tag: String::new(),
            group: group.map(GroupId),
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        }
    }

    fn group(n: u32, on: Option<&str>, column: u32) -> GroupDecl {
        GroupDecl {
            id: GroupId(n),
            name: String::new(),
            output: on.map(head),
            cell: Some(GridCell { column, row: 0 }),
        }
    }

    /// DP-1 shows group 10 of 10 and 11; group 12 is for DP-9, which is away. Window 1 in
    /// 10, 2 in 11, 3 in 12, 4 in none, 5 in 11 off every output.
    fn desk() -> World {
        World {
            serial: 7,
            outputs: vec![output(1, Some(10))],
            windows: vec![
                window(1, Some(1), Some(10)),
                window(2, Some(1), Some(11)),
                window(3, Some(1), Some(12)),
                window(4, Some(1), None),
                window(5, None, Some(11)),
            ],
            stack: vec![id(1), id(2), id(3), id(4), id(5)],
            window_focus: Some(id(1)),
            keyboard_owner_kind: OwnerKind::Window,
            pointer: Some(Point { x: 5.0, y: 6.0 }),
            groups: vec![
                group(10, Some("DP-1"), 0),
                group(11, Some("DP-1"), 1),
                group(12, Some("DP-9"), 0),
            ],
        }
    }

    fn request(kind: RequestKind) -> ToPolicy {
        ToPolicy::Request(Request {
            seq: 3,
            budget_ms: 100,
            kind,
        })
    }

    fn hints() -> ManageHints {
        ManageHints {
            app_id: "foot".into(),
            title: String::new(),
            parent: None,
            size: None,
            min_size: None,
            max_size: None,
            requested: WindowState::Normal,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        }
    }

    const POINTER: Option<Point> = Some(Point { x: 1.0, y: 2.0 });

    /// m4-stage2-freeze 7.1: the group of the output's, no group, and a group whose monitor
    /// is away show; another group of the output's hides (on no output too).
    #[test]
    fn a_window_is_hidden_by_its_group_only_where_its_output_shows_another() {
        let world = desk();
        let hidden: Vec<bool> = world
            .windows
            .iter()
            .map(|w| hidden_by_group(&world, w))
            .collect();
        assert_eq!(hidden, [false, true, false, false, true]);
    }

    /// Version 2: the world goes without its pointer, the rest as it is.
    #[test]
    fn a_world_of_version_2_has_no_pointer() {
        assert_eq!(
            outgoing(ToPolicy::FullState(desk()), 2),
            Some(ToPolicy::FullState(World {
                pointer: None,
                ..desk()
            }))
        );
    }

    #[test]
    fn a_change_of_the_world_goes_to_both_versions() {
        let delta = ToPolicy::WorldDelta(WorldDelta {
            serial: 8,
            base: 7,
            windows: Vec::new(),
            removed: Vec::new(),
            outputs: None,
            stack: None,
            window_focus: None,
            keyboard_owner: None,
            groups: None,
        });
        assert_eq!(outgoing(delta.clone(), 2), Some(delta.clone()));
        assert_eq!(outgoing(delta.clone(), 3), Some(delta));
    }

    /// The pointer of the requests and events that need it is version 2's (decision 7).
    #[test]
    fn the_pointer_of_a_request_or_an_event_is_version_2_s() {
        let manage = |pointer| RequestKind::Manage {
            id: id(1),
            hints: hints(),
            pointer,
        };
        let binding = |pointer| RequestKind::Binding {
            callback: CallbackId(4),
            pointer,
        };
        for (kind, bare) in [
            (manage(POINTER), manage(None)),
            (binding(POINTER), binding(None)),
        ] {
            assert_ne!(kind, bare);
            assert_eq!(outgoing(request(kind.clone()), 2), Some(request(kind)));
        }
        let started = |pointer| {
            ToPolicy::Event(Event::InteractiveStarted {
                id: id(1),
                kind: InteractiveKind::Move,
                pointer,
            })
        };
        assert_eq!(outgoing(started(POINTER), 2), Some(started(POINTER)));
        assert_eq!(outgoing(started(POINTER), 3), Some(started(POINTER)));
    }

    /// Version 2 says who asks to activate a window, and sends a token only for a client's.
    #[test]
    fn an_activation_has_its_source_from_version_2() {
        let activate = |token: Option<bool>, source| {
            request(RequestKind::Activate {
                id: id(1),
                token: token.map(|from_focused| ActivationToken {
                    from_focused,
                    from_press: false,
                }),
                source,
                mode: None,
            })
        };
        let client = Some(ActivationSource::Client);
        let switcher = Some(ActivationSource::Switcher);
        assert_eq!(
            outgoing(activate(Some(false), client), 2),
            Some(activate(Some(false), client))
        );
        assert_eq!(
            outgoing(activate(Some(true), switcher), 2),
            Some(activate(None, switcher))
        );
    }

    /// m7-stage4-freeze 1.1 and 2: a request to activate a window or a group names the
    /// declared overview mode it came from to a session of version 4 alone.
    #[test]
    fn the_overview_mode_of_a_request_goes_to_version_4_alone() {
        let mode = Some(OverviewModeId(5));
        let window = |mode| {
            request(RequestKind::Activate {
                id: id(1),
                token: None,
                source: Some(ActivationSource::Overview),
                mode,
            })
        };
        let group = |mode| {
            request(RequestKind::ActivateGroup {
                output: PolicyOutputId(1),
                group: GroupId(2),
                cause: GroupSwitchCause::Cube,
                mode,
            })
        };
        assert_eq!(outgoing(window(mode), 4), Some(window(mode)));
        assert_eq!(outgoing(group(mode), 4), Some(group(mode)));
        for version in [2, 3] {
            assert_eq!(outgoing(window(mode), version), Some(window(None)));
            assert_eq!(outgoing(group(mode), version), Some(group(None)));
        }
    }

    /// m7-stage4-freeze 2: a Custom action of an open mode is told to a session of version 4
    /// alone (a mode is declared on one alone), and a refusal of an overview mode is not told
    /// to a lower version.
    #[test]
    fn an_overview_s_custom_action_and_refusal_go_to_version_4_alone() {
        let custom = ToPolicy::Event(Event::OverviewCustom(OverviewCustom {
            mode: OverviewModeId(5),
            action: 7,
            window: Some(id(1)),
            group: None,
            output: PolicyOutputId(1),
            revision: 3,
            instance: 1,
            request: 1,
        }));
        assert_eq!(outgoing(custom.clone(), 4), Some(custom.clone()));
        for version in [2, 3] {
            assert_eq!(outgoing(custom.clone(), version), None, "version {version}");
        }
        let overview = ToPolicy::Event(Event::DeclarationsRefused(vec![RefusedDeclaration {
            declared_id: Some(5),
            shader: Vec::new(),
            reason: Some(DeclarationRefusal::Invalid),
            ..refused(DeclarationKind::Overview, false)
        }]));
        assert_eq!(outgoing(overview.clone(), 4), Some(overview.clone()));
        assert_eq!(outgoing(overview, 3), None);
    }

    fn refused(kind: DeclarationKind, stage_3: bool) -> RefusedDeclaration {
        RefusedDeclaration {
            kind,
            index: 2,
            detail: "why".into(),
            reason: stage_3.then_some(DeclarationRefusal::UnknownImage),
            image: if stage_3 { vec![7; 32] } else { Vec::new() },
            slot: stage_3.then_some(UiSlotId(3)),
            declared_id: None,
            shader: Vec::new(),
        }
    }

    fn ui_events() -> [Event; 3] {
        [
            Event::ImagesEvicted {
                keys: vec![vec![1; 32]],
            },
            Event::Ui(UiEvent {
                slot: UiSlotId(1),
                window: id(1),
                node: UiNodeId(4),
                kind: UiEventKind::Click,
                button: 0x110,
                revision: 2,
            }),
            Event::UiState(UiStateNotice {
                slot: UiSlotId(1),
                window: id(1),
                atoms: vec![true],
                revision: 2,
                rebuild_id: 9,
            }),
        ]
    }

    /// m6-stage3-freeze 2: version 3's requests and events are not sent to version 2 (nor
    /// 1), and version 3 is sent them.
    #[test]
    fn version_3_s_requests_and_events_are_not_sent_to_version_2() {
        let toplevel = request(RequestKind::Toplevel(ToplevelRequest {
            id: id(1),
            action: ToplevelAction::Activate,
        }));
        for version in [1, 2] {
            assert_eq!(outgoing(toplevel.clone(), version), None);
        }
        assert_eq!(outgoing(toplevel.clone(), 3), Some(toplevel));
        for event in ui_events() {
            let msg = ToPolicy::Event(event);
            assert_eq!(outgoing(msg.clone(), 1), None);
            assert_eq!(outgoing(msg.clone(), 2), None);
            assert_eq!(outgoing(msg.clone(), 3), Some(msg));
        }
    }

    /// m6-stage3-freeze 2: a refusal goes to version 2 in version 2's shape (and one of a
    /// declaration version 2 does not have not at all); version 3 has it whole.
    #[test]
    fn refusals_go_to_version_2_without_version_3_s_parts() {
        let all = ToPolicy::Event(Event::DeclarationsRefused(vec![
            refused(DeclarationKind::Group, true),
            refused(DeclarationKind::Ui, true),
            refused(DeclarationKind::Image, true),
        ]));
        assert_eq!(
            outgoing(all.clone(), 2),
            Some(ToPolicy::Event(Event::DeclarationsRefused(vec![refused(
                DeclarationKind::Group,
                false
            )])))
        );
        assert_eq!(outgoing(all.clone(), 3), Some(all));
        let ui_only = ToPolicy::Event(Event::DeclarationsRefused(vec![refused(
            DeclarationKind::Ui,
            true,
        )]));
        assert_eq!(outgoing(ui_only, 2), None);
        let none = ToPolicy::Event(Event::DeclarationsRefused(Vec::new()));
        assert_eq!(outgoing(none.clone(), 2), Some(none));
    }
}
