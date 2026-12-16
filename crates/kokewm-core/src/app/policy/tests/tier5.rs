// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the app with a policy host of the fifth stage of the contract and of the fourth
//! (m8-stage5-freeze 1.5, 2; step K of m8-plan 5): a session of version 5 has its parts of
//! version 5 (text shadows with their animation and mix, a live cursor, an overview mode's drop
//! and send) taken and held, and told when their shape is refused; a session of version 4 is
//! refused them whole (`NotInVersion`, warned once a kind) and told nothing of them. What the
//! app draws, plays and applies of them is in the waves' tests (the text shadows' in
//! `app::ui`, `tier5_cursors`, `tier5_overview_send`).

use koke_policy::contract::ui::{
    UiAnimation, UiBindTarget, UiBinding, UiInputComponent, UiInteraction, UiNode, UiNodeId,
    UiProperty, UiPropertyAnimation, UiSlotKind, UiStyle, UiTextShadow,
};
use koke_policy::contract::{
    Command, CursorDecl, CursorForm, CursorId, CursorLive, CursorLook, CursorScope,
    DeclarationKind, DeclarationRefusal, DeclareCursor, DeclareOverview, Event, OverviewAction,
    OverviewInput, OverviewModeId, OverviewSend, OverviewSendTarget, OverviewSendWindow,
    OverviewSource, OverviewTrigger, OverviewView, Point, ToPolicy, UiDeclare, UiSlotId,
};

use super::Hosted;
use crate::app::overview::modes::sample;
use crate::app::policy::remote::RemoteLimits;
use crate::app::ui::test_support::bar;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture;

/// What kokeWM warns once of each kind of command of a later version a session refused.
const REFUSED_LATER: &str =
    "refusing a command of a later version than the policy's session (warned once)";

fn hosted(version: u32) -> Hosted {
    Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        version,
    )
}

fn shadow() -> UiTextShadow {
    UiTextShadow {
        color: 0x0000_0066,
        radius: 3.0,
        offset_x: 0.0,
        offset_y: 1.0,
        spread: 0.0,
        blend: None,
    }
}

/// Slot `slot`'s bar whose title box has `count` text shadows, their animation and their mix.
fn shadowed(slot: u32, count: usize) -> Command {
    let mut decoration = bar(20);
    let title = &mut decoration.root.children[0];
    if let Some(style) = title.style.as_mut() {
        style.text_shadows = Some(vec![shadow(); count]);
    }
    title.animations = vec![UiPropertyAnimation {
        property: UiProperty::TextShadows,
        animation: UiAnimation::None,
    }];
    title.bindings = vec![UiBinding {
        target: UiBindTarget::TextShadowMix,
        source: UiInteraction::Pointer,
        component: UiInputComponent::X,
        stages: Vec::new(),
        mix_to: 0xffff_ffff,
        chase: None,
        spin_back: None,
        spin_back_ms_per_degree: 0.0,
    }];
    Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(slot),
        kind: Some(UiSlotKind::Decoration(decoration)),
        revision: 1,
    }))
}

/// A live cursor `id` of a ring that shrinks while pressed and turns with the pointer.
fn live(id: u32, look_is_an_image: bool) -> Command {
    let ring = UiNode {
        pressed: Some(UiStyle {
            opacity: Some(0.5),
            ..UiStyle::default()
        }),
        bindings: vec![UiBinding {
            target: UiBindTarget::Rotation,
            source: UiInteraction::Pointer,
            component: UiInputComponent::Angle,
            stages: Vec::new(),
            mix_to: 0,
            chase: None,
            spin_back: None,
            spin_back_ms_per_degree: 0.0,
        }],
        ..UiNode::new(UiNodeId(1))
    };
    let look = if look_is_an_image {
        CursorLook::Image(vec![7; 32])
    } else {
        CursorLook::Tree(Box::new(ring))
    };
    Command::DeclareCursor(Box::new(DeclareCursor {
        id: CursorId(id),
        cursor: Some(CursorDecl {
            look,
            hotspot: Point { x: 0.0, y: 0.0 },
            scope: CursorScope::Everywhere,
            form: CursorForm::Decorate,
            brightness: 0.0,
            live: Some(CursorLive { buttons: 0b11 }),
        }),
    }))
}

/// The default package's expo with M8's drop, or (`with_a_drag`) with a drag too.
fn expo_that_sends(with_a_drag: bool) -> DeclareOverview {
    let mut expo = (sample::default_modes().into_iter())
        .find(|m| {
            m.body
                .as_ref()
                .is_some_and(|b| b.source == OverviewSource::GroupGrid && b.drag.is_none())
        })
        .expect("the default package's expo");
    let cube_drag = (sample::default_modes().into_iter())
        .find_map(|m| m.body.and_then(|b| b.drag))
        .expect("the cube's drag");
    let body = expo.body.as_mut().expect("a body");
    let tile = (body.nodes.iter())
        .position(|n| n.view == OverviewView::Group && n.for_each)
        .expect("a workspace's tile");
    body.inputs.push(OverviewInput {
        on: OverviewTrigger::Drop(u32::try_from(tile).expect("a place")),
        action: Some(OverviewAction::SendWindow(OverviewSend {
            window: Some(OverviewSendWindow::Dragged),
            to: Some(OverviewSendTarget::UnderPointer),
            follow: false,
        })),
    });
    if with_a_drag {
        body.drag = Some(cube_drag);
    }
    expo
}

fn refusals(hosted: &mut Hosted) -> Vec<(DeclarationKind, u32, Option<DeclarationRefusal>)> {
    hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(Event::DeclarationsRefused(refused)) => Some(refused),
            _ => None,
        })
        .flatten()
        .map(|r| (r.kind, r.index, r.reason))
        .collect()
}

/// m8-stage5-freeze 2: a session of version 4 refuses each command with a part of version 5
/// whole (a UI declaration with text shadows, a live cursor, an overview mode with a drop),
/// warns once a kind, tells the host nothing of them and holds none of them.
#[test]
fn a_host_of_version_4_is_refused_the_parts_of_version_5_and_warned_once_a_kind() {
    let mut hosted = hosted(4);
    let expo = expo_that_sends(false);
    let id = expo.id;
    let ((), log) = capture(|| {
        hosted.send(vec![
            shadowed(1, 1),
            shadowed(2, 2),
            live(1, false),
            live(2, false),
            Command::DeclareOverview(Box::new(expo)),
        ]);
    });
    assert_eq!(log.lines(REFUSED_LATER).len(), 3, "{log:?}");
    assert_eq!(refusals(&mut hosted), []);
    let state = hosted.fixture.state();
    let declarations = state.policy.declarations();
    assert_eq!(declarations.ui().slots().count(), 0);
    assert!(declarations.cursors().is_empty());
    assert!(declarations.overviews().mode(id).is_none());
}

/// m8-stage5-freeze 1.2, 2: a session of version 5 has its parts of version 5 taken and held
/// as declared (text shadows with their animation and mix, a live cursor, expo's drop), with no
/// refusal told.
#[test]
fn a_host_of_version_5_has_its_parts_of_version_5_taken_and_held() {
    let mut hosted = hosted(5);
    let expo = expo_that_sends(false);
    let id = expo.id;
    hosted.send(vec![
        shadowed(1, 4),
        live(1, false),
        Command::DeclareOverview(Box::new(expo.clone())),
    ]);
    assert_eq!(refusals(&mut hosted), []);
    let state = hosted.fixture.state();
    let declarations = state.policy.declarations();
    let (_, _, decoration) = (declarations.ui().slots())
        .find(|(slot, ..)| *slot == UiSlotId(1))
        .expect("slot 1");
    let title = &decoration.root.children[0];
    assert_eq!(
        title.style.as_ref().and_then(|s| s.text_shadows.clone()),
        Some(vec![shadow(); 4])
    );
    assert_eq!(title.animations.len(), 1);
    assert_eq!(title.bindings.len(), 1);
    let cursor = declarations.cursors().get(CursorId(1)).expect("cursor 1");
    assert_eq!(cursor.live, Some(CursorLive { buttons: 0b11 }));
    let held = declarations.overviews().mode(id).expect("expo held");
    let checked = koke_policy::overview::check(expo).expect("its shape");
    assert_eq!(held.body, checked.body, "its drop held");
    assert_eq!(held.id, OverviewModeId(id.0));
}

/// m8-stage5-freeze 1.5: a session of version 5 is told the parts of version 5 whose shape is
/// refused (a fifth text shadow, a live image cursor, a drop in a mode with a drag), each by
/// its kind at its place, and the others are held.
#[test]
fn a_host_of_version_5_is_told_the_parts_of_version_5_refused_for_their_shape() {
    let mut hosted = hosted(5);
    hosted.send(vec![
        shadowed(1, 5),
        live(1, true),
        Command::DeclareOverview(Box::new(expo_that_sends(true))),
        shadowed(2, 1),
    ]);
    let invalid = Some(DeclarationRefusal::Invalid);
    let mut told = refusals(&mut hosted);
    told.sort_by_key(|(_, index, _)| *index);
    assert_eq!(
        told,
        [
            (DeclarationKind::Ui, 0, invalid),
            (DeclarationKind::Cursor, 1, invalid),
            (DeclarationKind::Overview, 2, invalid),
        ]
    );
    let state = hosted.fixture.state();
    let slots: Vec<UiSlotId> = (state.policy.declarations().ui().slots())
        .map(|(slot, ..)| slot)
        .collect();
    assert_eq!(slots, [UiSlotId(2)]);
}
