// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan U6): each window's emergency frame, laid out once for what it shows, again
//! when its focus, maximize, size, title or pointer changes; its buttons hovered and pressed
//! as a tree's are, their clicks and the drags of its title and edges; its title cut to the
//! room the buttons leave.

use koke_ui::{
    Action, Color, Fill, FixedAdvance, Hit, Paint, Part, Role, UiPoint, UiRect, WindowSize,
};

use super::{EmergencyFrames, FrameFacts};
use crate::app::ui::emergency::{INSETS, nodes};
use crate::app::ui::pointer::{BTN_LEFT, Clicked, Drag};
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::test_support::window;
use crate::app::ui::windows::PointerAction;
use crate::decor::DecorationButton;

fn facts(title: &str) -> FrameFacts {
    FrameFacts {
        size: WindowSize {
            width: 640,
            height: 400,
        },
        focused: true,
        maximized: false,
        title: title.into(),
        app_id: "foot".into(),
    }
}

fn follow(frames: &mut EmergencyFrames, shown: &[(u32, FrameFacts)]) -> Vec<u32> {
    let shown = shown.iter().map(|(n, f)| (window(*n), f.clone())).collect();
    frames
        .follow(shown, &FixedAdvance::default())
        .into_iter()
        .map(|w| (1..10).find(|n| window(*n) == w).expect("a test window"))
        .collect()
}

fn frame_of(revision: &UiSceneRevision, node: koke_ui::NodeId) -> UiRect {
    revision.layout().get(node).expect("laid out").frame
}

fn center(rect: UiRect) -> UiPoint {
    UiPoint::new(
        rect.left() + rect.width() / 2.0,
        rect.top() + rect.height() / 2.0,
    )
}

/// The solid fill `node` paints in `revision`'s scene.
fn fill(revision: &UiSceneRevision, node: koke_ui::NodeId) -> Option<Color> {
    revision.scene().items().iter().find_map(|item| {
        match (&item.paint, item.node == node && item.part == Part::Fill) {
            (Paint::Fill(Fill::Solid(color)), true) => Some(*color),
            _ => None,
        }
    })
}

fn shadows(revision: &UiSceneRevision) -> usize {
    revision
        .scene()
        .items()
        .iter()
        .filter(|item| matches!(item.paint, Paint::Shadow(_)))
        .count()
}

/// ADR-045: a rule for an app ID and a title together hides the title the frame draws.
#[test]
fn a_frame_goes_by_its_windows_title_and_app_id() {
    let mut frames = EmergencyFrames::default();
    follow(&mut frames, &[(1, facts("t"))]);
    let other = FrameFacts {
        app_id: "browser".into(),
        ..facts("t")
    };
    for (facts, app_id) in [(facts("t"), "foot"), (other, "browser")] {
        follow(&mut frames, &[(1, facts)]);
        let names = frames.revision(window(1)).expect("laid out").names();
        let said: Vec<_> = names.iter().map(|n| (&*n.app_id, &*n.title)).collect();
        assert_eq!(said, [(app_id, "t")]);
    }
}

#[test]
fn a_window_s_frame_is_laid_out_once_for_what_it_shows() {
    let mut frames = EmergencyFrames::default();
    assert_eq!(follow(&mut frames, &[(1, facts("t"))]), [1]);
    let first = frames.revision(window(1)).expect("laid out").clone();
    assert_eq!(first.insets(), INSETS);
    let outer = first.scene().outer();
    assert_eq!(
        (outer.width(), outer.height()),
        (640.0 + 6.0, 400.0 + 31.0),
        "the window inside the insets"
    );
    assert_eq!(fill(&first, nodes::FRAME), Some(Color(0x2222_22AA)));
    assert_eq!(shadows(&first), 1, "it floats: Wayfire's shadow");

    assert!(
        follow(&mut frames, &[(1, facts("t"))]).is_empty(),
        "nothing changed"
    );
    assert_eq!(
        frames.revision(window(1)).map(UiSceneRevision::id),
        Some(first.id())
    );

    let unfocused = FrameFacts {
        focused: false,
        ..facts("t")
    };
    assert_eq!(follow(&mut frames, &[(1, unfocused)]), [1]);
    let now = frames.revision(window(1)).expect("laid out");
    assert_ne!(now.id(), first.id());
    assert_eq!(fill(now, nodes::FRAME), Some(Color(0x3333_33DD)));

    let maximized = FrameFacts {
        maximized: true,
        ..facts("t")
    };
    assert_eq!(follow(&mut frames, &[(1, maximized)]), [1]);
    let now = frames.revision(window(1)).expect("laid out");
    assert_eq!(shadows(now), 0, "a maximized window casts none");
    assert!(now.layout().get(nodes::RESTORE).is_some());
    assert!(now.layout().get(nodes::MAXIMIZE).is_none());

    for changed in [
        FrameFacts {
            title: "another".into(),
            ..facts("t")
        },
        FrameFacts {
            size: WindowSize {
                width: 300,
                height: 200,
            },
            ..facts("t")
        },
    ] {
        assert_eq!(follow(&mut frames, &[(1, changed)]), [1]);
    }
    frames.remeasure();
    assert_eq!(
        frames.revision(window(1)).map(|r| r.insets()),
        Some(INSETS),
        "kept until laid out again"
    );
    assert_eq!(
        follow(
            &mut frames,
            &[(
                1,
                FrameFacts {
                    size: WindowSize {
                        width: 300,
                        height: 200
                    },
                    ..facts("t")
                }
            )]
        ),
        [1],
        "measured anew"
    );
}

#[test]
fn a_window_that_shows_it_no_more_lets_it_go() {
    let mut frames = EmergencyFrames::default();
    assert_eq!(
        follow(&mut frames, &[(1, facts("a")), (2, facts("b"))]),
        [1, 2]
    );
    assert!(follow(&mut frames, &[(2, facts("b"))]).is_empty());
    assert!(frames.revision(window(1)).is_none());
    assert!(frames.revision(window(2)).is_some());
    assert_eq!(
        follow(&mut frames, &[(1, facts("a")), (2, facts("b"))]),
        [1],
        "back: laid out anew"
    );
}

/// A button hovered is lighter, pressed darker (m6-plan 4.5), at once; a press and a
/// release on it works it; the title moves the window and the edges resize it.
#[test]
fn the_pointer_works_its_buttons_title_and_edges() {
    let mut frames = EmergencyFrames::default();
    follow(&mut frames, &[(1, facts("t"))]);
    let laid = frames.revision(window(1)).expect("laid out").clone();
    let close = center(frame_of(&laid, nodes::CLOSE));
    let disc = fill(&laid, nodes::CLOSE).expect("a disc");
    assert_eq!(disc, Color(0x9999_A15C));

    assert!(frames.pointer_motion(window(1), Some(close.into())));
    assert!(
        !frames.pointer_motion(window(1), Some(close.into())),
        "the same"
    );
    assert_eq!(follow(&mut frames, &[(1, facts("t"))]), [1], "hovered");
    let hovered = frames.revision(window(1)).expect("laid out");
    assert_eq!(fill(hovered, nodes::CLOSE), Some(Color(0xBBBB_C27A)));
    assert_eq!(
        fill(hovered, nodes::MINIMIZE),
        Some(disc),
        "the other buttons keep theirs"
    );

    assert_eq!(
        frames.pointer_button(window(1), Some(close.into()), BTN_LEFT, true),
        None
    );
    assert!(frames.pressed(window(1)));
    assert_eq!(follow(&mut frames, &[(1, facts("t"))]), [1], "pressed");
    let held = frames.revision(window(1)).expect("laid out");
    assert_eq!(fill(held, nodes::CLOSE), Some(Color(0x6666_6C7A)));
    assert_eq!(
        frames.pointer_button(window(1), Some(close.into()), BTN_LEFT, false),
        Some(PointerAction::Click(Clicked::Button(
            DecorationButton::Close
        )))
    );
    assert!(!frames.pressed(window(1)));

    assert_eq!(
        frames.pointer_button(
            window(1),
            Some(UiPoint::new(40.0, 15.0).into()),
            BTN_LEFT,
            true
        ),
        Some(PointerAction::Drag(Drag::Move)),
        "the title"
    );
    assert_eq!(
        frames.pointer_button(window(1), None, BTN_LEFT, false),
        None
    );
    let resize = frames.pointer_button(
        window(1),
        Some(UiPoint::new(1.0, 200.0).into()),
        BTN_LEFT,
        true,
    );
    assert!(
        matches!(resize, Some(PointerAction::Drag(Drag::Resize(edges))) if edges.left && !edges.top),
        "the left edge: {resize:?}"
    );
    let _ = frames.pointer_button(window(1), None, BTN_LEFT, false);
    assert!(frames.pointer_motion(window(1), None), "off it");
    assert_eq!(follow(&mut frames, &[(1, facts("t"))]), [1]);
    assert_eq!(
        fill(frames.revision(window(1)).expect("laid out"), nodes::CLOSE),
        Some(disc)
    );
}

/// A title longer than the room the buttons leave is cut to it: its box ends left of the
/// minimize button, and it is drawn in that room (with its ellipsis); the buttons keep their
/// size where the window has room for them, and stay in the window at every width (m6-plan
/// U6's title truncation).
#[test]
fn a_long_title_is_cut_to_the_room_the_buttons_leave() {
    let mut frames = EmergencyFrames::default();
    let long = "a title much longer than the window is wide, ".repeat(8);
    for width in [64, 100, 640] {
        let at = FrameFacts {
            size: WindowSize { width, height: 48 },
            ..facts(&long)
        };
        follow(&mut frames, &[(1, at)]);
        let laid = frames.revision(window(1)).expect("laid out");
        let text = frame_of(laid, nodes::TEXT);
        let outer = laid.scene().outer();
        let close = frame_of(laid, nodes::CLOSE);
        assert!(
            close.right() <= outer.right() - 3.0,
            "{width}: the close button in the frame: {close:?}"
        );
        if width >= 100 {
            // There is room for the three: the title gives its room up, not the buttons (but
            // for a fraction of a px: the title's shrink is the contract's most, 64).
            for button in [nodes::MINIMIZE, nodes::MAXIMIZE, nodes::CLOSE] {
                let b = frame_of(laid, button);
                assert!(
                    b.width() >= 17.0 && b.width() <= 17.5,
                    "{width}: {button:?} keeps its 17.5: {b:?}"
                );
            }
        }
        if let Some(minimize) = laid.layout().get(nodes::MINIMIZE).map(|b| b.frame) {
            assert!(
                text.right() <= minimize.left() + 1e-3,
                "{width}: {text:?} ends before {minimize:?}"
            );
        }
        let run = laid
            .scene()
            .items()
            .iter()
            .find(|i| i.node == nodes::TEXT && matches!(i.paint, Paint::Text(_)))
            .expect("the title is drawn");
        assert_eq!(run.frame, text, "{width}: drawn in its room");
        let hit = laid.hits().at(center(close));
        assert!(
            matches!(
                hit,
                Some(Hit::Decoration {
                    action: Action::Role {
                        role: Role::Close,
                        ..
                    },
                    ..
                })
            ),
            "{width}: {hit:?}"
        );
    }
}
