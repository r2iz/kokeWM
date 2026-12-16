// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: a live cursor through the contract (m8-plan 3.2's L2 rows of the hosts; m8-stage5-freeze
//! 1.4, 2): a host of the fifth stage's live cursor draws its pressed picture from the frame
//! after a press, keeps its press and its pictures when the host declares it again unchanged (a
//! hot reload's batch), and goes with GiveUp (the plain cursor); a tree with a pressed style of a
//! host of the third or fourth stage is no live cursor and stays at rest. (A host of version 4 is
//! refused a live cursor: `tier5`.)

use std::rc::Rc;

use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiNodeId, UiStyle};
use koke_policy::contract::{
    Command, CursorDecl, CursorForm, CursorId, CursorLive, CursorLook, CursorScope, DeclareCursor,
    Point,
};

use super::Hosted;
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;

fn hosted(version: u32) -> Hosted {
    let mut hosted = Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        version,
    );
    hosted.fixture.pointer_at(100.0, 100.0);
    hosted
}

/// Cursor 1 everywhere: a 16 px red box, half transparent while pressed; live (every button)
/// or not.
pub(super) fn ring(live: bool) -> Command {
    let root = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(16.0)),
            height: Some(UiLength::Px(16.0)),
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        pressed: Some(UiStyle {
            opacity: Some(0.5),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    Command::DeclareCursor(Box::new(DeclareCursor {
        id: CursorId(1),
        cursor: Some(CursorDecl {
            look: CursorLook::Tree(Box::new(root)),
            hotspot: Point { x: 0.0, y: 0.0 },
            scope: CursorScope::Everywhere,
            form: CursorForm::Decorate,
            brightness: 0.0,
            live: live.then_some(CursorLive { buttons: 0 }),
        }),
    }))
}

/// The picture output's frame draws now, and whether it asks for the next frame.
fn frame(hosted: &mut Hosted) -> Option<(Rc<[u8]>, bool)> {
    let id = hosted.fixture.output_id();
    let drawn = hosted.fixture.state_mut().scene_for(id).cursor_decoration;
    let animating = hosted.fixture.state().output_animating(id);
    drawn.map(|d| (d.picture.pixels, animating))
}

/// A host of version 5: its live cursor draws pressed from the frame after the press; the same
/// declaration again (a hot reload's batch) keeps its press and its pictures; GiveUp leaves the
/// plain cursor alone.
#[test]
fn a_hosts_live_cursor_plays_keeps_through_a_reload_and_goes_with_giveup() {
    let mut hosted = hosted(5);
    hosted.send(vec![ring(true)]);
    let (rest, _) = frame(&mut hosted).expect("drawn");
    assert_eq!(rest[3], 255);
    hosted.fixture.button(BTN_LEFT, true);
    let (behind, animating) = frame(&mut hosted).expect("drawn");
    assert!(Rc::ptr_eq(&behind, &rest) && animating, "a frame behind");
    let (pressed, animating) = frame(&mut hosted).expect("drawn");
    assert_eq!(pressed[3], 128);
    assert!(!animating);

    hosted.send(vec![ring(true)]);
    let (kept, animating) = frame(&mut hosted).expect("drawn");
    assert!(
        Rc::ptr_eq(&kept, &pressed),
        "the same declaration keeps its press and its pictures (a new one would raster anew)"
    );
    assert!(!animating);
    hosted.fixture.button(BTN_LEFT, false);

    hosted.fixture.state_mut().policy_given_up();
    assert_eq!(frame(&mut hosted), None, "GiveUp: the plain cursor");
}

/// A host of the third or fourth stage: a tree with a pressed style is no live cursor, drawn at
/// rest whatever the buttons, asking for no frame.
#[test]
fn a_tree_of_an_earlier_stage_stays_at_rest_when_pressed() {
    for version in [3, 4] {
        let mut hosted = hosted(version);
        hosted.send(vec![ring(false)]);
        let (rest, _) = frame(&mut hosted).expect("drawn");
        assert_eq!(rest[3], 255, "version {version}: opaque at rest");
        hosted.fixture.button(BTN_LEFT, true);
        for _ in 0..2 {
            let (shown, animating) = frame(&mut hosted).expect("drawn");
            assert!(Rc::ptr_eq(&shown, &rest), "version {version}: at rest");
            assert!(!animating);
        }
        hosted.fixture.button(BTN_LEFT, false);
    }
}
