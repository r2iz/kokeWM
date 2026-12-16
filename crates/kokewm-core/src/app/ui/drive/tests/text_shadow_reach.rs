// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m8-plan 3.1's `shadow_reach` row; J-8430): a window whose title's text shadow alone
//! reaches the next output is drawn there too, read as a box shadow's reach at rest; and
//! (judgment-log 145, C2-3 of the M8 review) one whose text shadow or box shadow reaches it
//! through a rest transform (an ancestor's offset) is too, its reach read through the
//! transform; a text run taller than its box reaches as far as the run (W2C-5 of the W2
//! review); the output the text shadow alone reaches asks for the frames of the decoration's
//! motion (GX-01, judgment-log 146.8); a paint with no shadow that its rest transform moves
//! past the frame reaches as far (GR-06 of the GX-01 recheck, judgment-log 145.6).

use koke_policy::contract::ui::{
    UiAnimation, UiDecoration, UiFill, UiShadow, UiSpring, UiStyle, UiTextShadow, UiVec2,
};

use super::{Hosted, declare, rect};
use crate::app::policy::bridge::Effect;
use crate::app::ui::test_support::bar;
use crate::testkit::fixture::Fixture;
use crate::wm::ops::WmOp;

/// The decoration has no box shadow: only its title's text shadow (16 + 2 + 4 and a pixel)
/// reaches past its frame, which ends 10 px left of the right output.
#[test]
fn a_window_whose_text_shadow_alone_reaches_the_next_output_is_drawn_there() {
    let mut hosted = Hosted::speaking(Fixture::two_outputs().expect("a fixture"), 5);
    let plain = bar(20);
    let mut shadowed = plain.clone();
    shadowed.root.children[0].children[0].style = Some(UiStyle {
        text_shadows: Some(vec![UiTextShadow {
            color: 0x0000_00CC,
            radius: 16.0,
            offset_x: 4.0,
            offset_y: 0.0,
            spread: 2.0,
            blend: None,
        }]),
        ..UiStyle::default()
    });
    hosted.send(vec![declare(1, 1, plain)]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_, id) = hosted.map_ssd(&mut client, "t");
    let frame = hosted.fixture.state().windows().rect(id).expect("placed");
    let width = frame.size().w();
    hosted
        .fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(
            id,
            rect(1280.0 - 10.0 - width, 100.0, width, frame.size().h()),
        )));
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let right = hosted.fixture.output_ids()[1];
    let window = hosted
        .fixture
        .state()
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    assert_eq!(hosted.fixture.state().shadow_reach(id, &window), 0.0);
    assert!(
        hosted
            .fixture
            .state_mut()
            .scene_for(right)
            .windows
            .is_empty()
    );

    hosted.send(vec![declare(1, 2, shadowed)]);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        hosted.fixture.state().shadow_reach(id, &window),
        16.0 + 2.0 + 4.0 + 1.0
    );
    assert_eq!(
        hosted.fixture.state_mut().scene_for(right).windows.len(),
        1,
        "the text shadow reaches it: {:?}",
        hosted.fixture.state().windows().rect(id)
    );
}

/// Places `id` so that its frame ends 10 px left of the right output.
fn ten_px_short_of_the_right_output(hosted: &mut Hosted, id: crate::wm::WindowId) {
    let frame = hosted.fixture.state().windows().rect(id).expect("placed");
    let width = frame.size().w();
    hosted
        .fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(
            id,
            rect(1280.0 - 10.0 - width, 100.0, width, frame.size().h()),
        )));
}

/// Judgment-log 145 (C2-3 of the M8 review; J-8430 revised): the bar moved 40 px right at rest
/// moves its title, whose box spans it, and the title's text shadow (4 and a pixel) with it, so
/// that the shadow reaches 45 px past the frame, which ends 10 px left of the right output: the
/// right output draws the window; its own reach (5) would not.
#[test]
fn a_text_shadow_moved_by_a_rest_offset_reaches_the_next_output() {
    let mut hosted = Hosted::speaking(Fixture::two_outputs().expect("a fixture"), 5);
    let mut moved = bar(20);
    moved.root.children[0]
        .style
        .as_mut()
        .expect("the bar's style")
        .offset = Some(UiVec2 { x: 40.0, y: 0.0 });
    moved.root.children[0].children[0].style = Some(UiStyle {
        grow: Some(1.0),
        text_shadows: Some(vec![UiTextShadow {
            color: 0x0000_00CC,
            radius: 4.0,
            offset_x: 0.0,
            offset_y: 0.0,
            spread: 0.0,
            blend: None,
        }]),
        ..UiStyle::default()
    });
    hosted.send(vec![declare(1, 1, moved)]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_, id) = hosted.map_ssd(&mut client, "t");
    ten_px_short_of_the_right_output(&mut hosted, id);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let window = hosted
        .fixture
        .state()
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    assert_eq!(
        hosted.fixture.state().shadow_reach(id, &window),
        40.0 + 4.0 + 1.0
    );
    let right = hosted.fixture.output_ids()[1];
    assert_eq!(
        hosted.fixture.state_mut().scene_for(right).windows.len(),
        1,
        "the moved text shadow reaches it: {:?}",
        hosted.fixture.state().windows().rect(id)
    );
}

/// Judgment-log 145 (C2-3 of the M8 review): a box shadow is read through its node's rest
/// transform too: the bar moved 40 px right casts its shadow (2 and a pixel) 43 px past the
/// frame.
#[test]
fn a_box_shadow_moved_by_a_rest_offset_reaches_the_next_output() {
    let mut hosted = Hosted::speaking(Fixture::two_outputs().expect("a fixture"), 5);
    let mut moved = bar(20);
    let style = moved.root.children[0]
        .style
        .as_mut()
        .expect("the bar's style");
    style.offset = Some(UiVec2 { x: 40.0, y: 0.0 });
    style.shadows = Some(vec![UiShadow {
        color: 0x0000_00CC,
        radius: 2.0,
        offset_x: 0.0,
        offset_y: 0.0,
        spread: 0.0,
        blend: None,
    }]);
    hosted.send(vec![declare(1, 1, moved)]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_, id) = hosted.map_ssd(&mut client, "t");
    ten_px_short_of_the_right_output(&mut hosted, id);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let window = hosted
        .fixture
        .state()
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    assert_eq!(
        hosted.fixture.state().shadow_reach(id, &window),
        40.0 + 2.0 + 1.0
    );
    let right = hosted.fixture.output_ids()[1];
    assert_eq!(
        hosted.fixture.state_mut().scene_for(right).windows.len(),
        1,
        "the moved box shadow reaches it"
    );
}

/// Judgment-log 145 (W2C-5 of the W2 review): a text run taller than its node's box is centred
/// on it by its measured height (`UiPlace::text_origin`), so that its glyphs and its text
/// shadow reach half the difference farther up and down: the reach reads that too. The title of
/// 60 px (75 px high as the fixture measures it) in the 20 px bar at the frame's top, its text
/// shadow 4 and a pixel: 27.5 and 5 past the frame, where the box alone reads 5.
#[test]
fn a_text_shadow_of_a_run_taller_than_its_box_reaches_as_far_as_the_run() {
    let mut hosted = Hosted::speaking(Fixture::two_outputs().expect("a fixture"), 5);
    let mut tall = bar(20);
    tall.root.children[0].children[0].style = Some(UiStyle {
        font_size: Some(60.0),
        text_shadows: Some(vec![UiTextShadow {
            color: 0x0000_00CC,
            radius: 4.0,
            offset_x: 0.0,
            offset_y: 0.0,
            spread: 0.0,
            blend: None,
        }]),
        ..UiStyle::default()
    });
    hosted.send(vec![declare(1, 1, tall)]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_, id) = hosted.map_ssd(&mut client, "t");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let window = hosted
        .fixture
        .state()
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    assert_eq!(
        hosted.fixture.state().shadow_reach(id, &window),
        (60.0 * 1.25 - 20.0) / 2.0 + 4.0 + 1.0
    );
}

/// The bar of a 20 px top whose title, at `opacity` on a spring, casts the text shadow of
/// [`a_window_whose_text_shadow_alone_reaches_the_next_output_is_drawn_there`].
fn sprung_title(opacity: f32) -> UiDecoration {
    let mut d = bar(20);
    let title = &mut d.root.children[0].children[0];
    title.animation = Some(UiAnimation::Spring(UiSpring {
        response: 0.5,
        damping_fraction: 1.0,
    }));
    title.style = Some(UiStyle {
        opacity: Some(opacity),
        text_shadows: Some(vec![UiTextShadow {
            color: 0x0000_00CC,
            radius: 16.0,
            offset_x: 4.0,
            offset_y: 0.0,
            spread: 2.0,
            blend: None,
        }]),
        ..UiStyle::default()
    });
    d
}

/// GX-01 (judgment-log 146.8): the decoration of a window whose title's text shadow alone
/// reaches the right output moves (its title's opacity, on a spring): the right output draws
/// the window, so it asks for the motion's frames as the left one does. Before, only the
/// outputs the window's surfaces were on asked, and the right output kept the motion's first
/// frame until something else asked it (a commit elsewhere did before P4b).
#[test]
fn a_moving_decoration_asks_the_output_only_its_text_shadow_reaches() {
    let mut hosted = Hosted::speaking(Fixture::two_outputs().expect("a fixture"), 5);
    hosted.send(vec![declare(1, 1, sprung_title(1.0))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_, id) = hosted.map_ssd(&mut client, "t");
    ten_px_short_of_the_right_output(&mut hosted, id);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let [left, right] = hosted.fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let animating = |hosted: &Hosted| {
        let state = hosted.fixture.state();
        [left, right].map(|o| state.decorations_animating(o))
    };
    assert_eq!(
        hosted.fixture.state_mut().scene_for(right).windows.len(),
        1,
        "the text shadow reaches it"
    );
    assert_eq!(animating(&hosted), [false, false], "at rest");

    hosted.send(vec![declare(1, 2, sprung_title(0.2))]);
    assert_eq!(
        animating(&hosted),
        [true, true],
        "both draw it moving, and both ask"
    );
}

/// GR-06 of the GX-01 recheck (judgment-log 145.6): a paint with no shadow is read through its
/// rest transform too: the bar's fill, moved 40 px right at rest, reaches 40 px past the
/// frame, which ends 10 px left of the right output: the right output draws the window. Not
/// moved, the fill stays within the frame and the right output draws none.
#[test]
fn a_fill_moved_by_a_rest_offset_reaches_the_next_output() {
    for (x, reach, on_right) in [(0.0, 0.0, 0), (40.0, 40.0, 1)] {
        let mut hosted = Hosted::speaking(Fixture::two_outputs().expect("a fixture"), 5);
        let mut moved = bar(20);
        let style = moved.root.children[0]
            .style
            .as_mut()
            .expect("the bar's style");
        style.offset = Some(UiVec2 { x, y: 0.0 });
        style.fill = Some(UiFill::Solid(0x3366_99FF));
        hosted.send(vec![declare(1, 1, moved)]);
        let mut client = hosted.fixture.connect().expect("a client");
        let (_, id) = hosted.map_ssd(&mut client, "t");
        ten_px_short_of_the_right_output(&mut hosted, id);
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
        let window = hosted
            .fixture
            .state()
            .windows()
            .get(id)
            .expect("the window")
            .window()
            .clone();
        assert_eq!(
            hosted.fixture.state().shadow_reach(id, &window),
            reach,
            "moved {x} px"
        );
        let right = hosted.fixture.output_ids()[1];
        assert_eq!(
            hosted.fixture.state_mut().scene_for(right).windows.len(),
            on_right,
            "moved {x} px: {:?}",
            hosted.fixture.state().windows().rect(id)
        );
    }
}
