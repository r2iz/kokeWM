// SPDX-License-Identifier: GPL-3.0-or-later
//! However many of one batch's declarations kokeWM refuses, the host is told of each and stays
//! connected.

use koke_policy::contract::ui::{UiNode, UiNodeId, UiVec2};
use koke_policy::contract::{
    BindingAction, BindingDecl, BindingFlags, CallbackId, Command, CursorDecl, CursorForm,
    CursorId, CursorLook, CursorScope, DeclarationKind, DeclareCursor, DeclareEffect, EffectBody,
    EffectId, EffectInput, Event, FromPolicy, GroupDecl, GroupId, Overlay, OverlayAnchor,
    OverlayId, Point, RefusedDeclaration, ShowOverlay, ToPolicy, UiPatch, UiSlotId,
};
use koke_policy::wire::{Encoder, MAX_FRAME};

use super::Hosted;
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fixture::Fixture;

/// A host of the eighth stage whose socket holds next to nothing.
fn hosted() -> Hosted {
    let fixture = Fixture::new().expect("a fixture");
    Hosted::opened(fixture, RemoteLimits::default(), 8, true)
}

/// As many of `command`'s as go into one frame.
fn a_frame_of(command: impl Fn(u32) -> Command) -> Vec<Command> {
    let bytes = |commands| {
        let msg = FromPolicy::Commands(commands);
        Encoder::new(usize::MAX).encode(msg).expect("a frame").len()
    };
    let mut room = MAX_FRAME - 16;
    (0..)
        .map(command)
        .take_while(|command| {
            let twice = bytes(vec![command.clone(), command.clone()]);
            let left = room.checked_sub(twice - bytes(vec![command.clone()]));
            room = left.unwrap_or(0);
            left.is_some()
        })
        .collect()
}

/// What the host is told of `commands`, sent as one batch, as it reads: all that comes before a
/// message the user sends after it.
fn told(hosted: &mut Hosted, commands: Vec<Command>) -> Vec<Event> {
    // In parts, since neither end's socket holds the frame.
    let batch = Encoder::default().encode(FromPolicy::Commands(commands));
    for part in batch.expect("a frame").chunks(1024) {
        hosted.host.send_raw(part);
        assert!(hosted.readable(), "cut");
    }
    let sent = hosted
        .fixture
        .state_mut()
        .send_policy_message("after".into(), String::new());
    assert_eq!(sent, Ok(()), "still connected");
    let mut told = Vec::new();
    for _ in 0..1_000_000 {
        for msg in hosted.host.pending() {
            match msg {
                ToPolicy::Event(Event::Message(_)) => return told,
                ToPolicy::Event(event) => told.push(event),
                _ => {}
            }
        }
        let conn = hosted.conn;
        assert!(hosted.fixture.state_mut().policy_writable(conn), "cut");
    }
    panic!("the message never came");
}

fn refusals(told: Vec<Event>) -> Vec<RefusedDeclaration> {
    told.into_iter()
        .filter_map(|event| match event {
            Event::DeclarationsRefused(refused) => Some(refused),
            _ => None,
        })
        .flatten()
        .collect()
}

/// Every command of a batch as large as one can be is refused, and told, in its place.
#[track_caller]
fn all_are_told(kind: DeclarationKind, command: impl Fn(u32) -> Command) {
    let commands = a_frame_of(command);
    let count = commands.len();
    let refused = refusals(told(&mut hosted(), commands));
    assert_eq!(refused.len(), count);
    for (place, refusal) in refused.iter().enumerate() {
        assert_eq!((refusal.kind, refusal.index as usize), (kind, place));
        assert!(refusal.reason.is_some());
    }
    assert!(!refused[0].detail.is_empty(), "the first says why");
}

#[test]
fn a_batch_of_patches_for_no_slot() {
    all_are_told(DeclarationKind::Ui, |_| {
        Command::UiPatch(UiPatch {
            slot: UiSlotId(1),
            ops: Vec::new(),
            window: None,
            revision: 0,
            rebuild_id: None,
        })
    });
}

#[test]
fn a_batch_of_cursors_kokewm_does_not_take() {
    all_are_told(DeclarationKind::Cursor, |n| {
        Command::DeclareCursor(Box::new(DeclareCursor {
            id: CursorId(n),
            cursor: Some(CursorDecl {
                look: CursorLook::Image(Vec::new()),
                hotspot: Point { x: 0.0, y: 0.0 },
                scope: CursorScope::Everywhere,
                form: CursorForm::Replace,
                brightness: 0.0,
                live: None,
            }),
        }))
    });
}

#[test]
fn a_batch_of_effects_kokewm_does_not_take() {
    all_are_told(DeclarationKind::Effect, |n| {
        Command::DeclareEffect(Box::new(DeclareEffect {
            id: EffectId(n),
            body: Some(EffectBody {
                kinds: Vec::new(),
                atoms: Vec::new(),
                cases: Vec::new(),
                input: EffectInput::Window,
                reach: 0.0,
                fallback: None,
                shader: None,
                bindings: Vec::new(),
            }),
            default_package: false,
            stands_for: None,
        }))
    });
}

#[test]
fn a_batch_of_overlays() {
    let commands = a_frame_of(|n| {
        Command::ShowOverlay(Box::new(ShowOverlay {
            id: OverlayId(n),
            overlay: Some(Overlay {
                tree: UiNode::new(UiNodeId(1)),
                output: None,
                anchor: OverlayAnchor::Bottom,
                margin: UiVec2 { x: 0.0, y: 0.0 },
                duration_ms: 0,
            }),
        }))
    });
    let count = commands.len();
    let refused = refusals(told(&mut hosted(), commands));
    let places: Vec<usize> = refused.iter().map(|r| r.index as usize).collect();
    assert_eq!(places, (0..count).collect::<Vec<_>>());
}

/// One list whose items share an id: every one but the first is refused.
#[test]
fn a_list_of_groups_of_one_id() {
    let group = GroupDecl {
        id: GroupId(1),
        name: String::new(),
        output: None,
        cell: None,
    };
    let groups = vec![group; 170_000];
    let refused = refusals(told(&mut hosted(), vec![Command::DeclareGroups(groups)]));
    assert_eq!(refused.len(), 169_999);
}

/// The refused bindings are one statement, told whole: a host takes what it does not name as
/// bound.
#[test]
fn a_list_of_bindings_that_cannot_be_read() {
    let binding = |n: u32| BindingDecl {
        spec: format!("{n:x}?"),
        action: BindingAction::Callback(CallbackId(0)),
        flags: BindingFlags::default(),
    };
    let bindings: Vec<BindingDecl> = (0..60_000).map(binding).collect();
    let specs: Vec<String> = bindings.iter().map(|b| b.spec.clone()).collect();
    let told = told(&mut hosted(), vec![Command::SetBindings(bindings)]);
    let [Event::BindingsRefused(refused)] = &told[..] else {
        panic!("one statement: {} events", told.len());
    };
    let named: Vec<&str> = refused.iter().map(|r| &*r.spec).collect();
    assert_eq!(named, specs);
    assert!(!refused[0].detail.is_empty(), "the first says why");
}
