// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the live cursor (m8-plan 3.2's kokewm-core rows; m8-stage5-freeze 1.4): the cursor's
//! rule of the playback (no hover, every node pressed, a click on every release but a
//! cancel's), its buttons' edges, the press's source in the dead zone of the angle, the
//! pointer's angle unwinding across turns, its appearance and what it does while it does not
//! show; an angle's chase and spin back (judgment-log 132.3): the chase of each reading, the
//! way back from the value drawn, the take-over of a way back by a new press or the pointer
//! after a cancel, and today's paths without them.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use koke_anim::{Curve, Lut};
use koke_time::MonoTime;
use koke_ui::{
    Animation, Animator, BindTarget, Binding, BindingSource, Color, Content, Decoration, Fill,
    InputComponent, Insets, Length, Look, Motion, MotionValue, Node, NodeId, Segment, SpinBack,
    StateSpace, Style, Track, Tree, Trigger, Vec2,
};

use super::{LiveButtons, LiveCursor, LiveScenes};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_EXTRA: u32 = 0x114;
const BTN_FORWARD: u32 = 0x115;
const RED: Color = Color(0xFF00_00FF);

fn at(ms: u64) -> MonoTime {
    MonoTime::ORIGIN
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

/// A track of `trigger` that moves to `value` in 200 ms, linear.
fn track(trigger: Trigger, value: MotionValue) -> Track {
    Track {
        trigger,
        segments: vec![Segment {
            delay_ms: 0,
            duration_ms: 200,
            value,
            curve: None,
        }],
        repeat: None,
    }
}

fn bound(target: BindTarget, source: BindingSource, component: InputComponent) -> Binding {
    Binding {
        target,
        source,
        component,
        stages: Vec::new(),
        mix_to: Color::TRANSPARENT,
        chase: Animation::None,
        spin_back: None,
    }
}

/// A 24 px red ring (node 1) half transparent while pressed, with `tracks` and `bindings`.
fn ring(tracks: Vec<Track>, bindings: Vec<Binding>) -> LiveScenes {
    let root = Node {
        style: Style {
            width: Some(Length::Px(24.0)),
            height: Some(Length::Px(24.0)),
            fill: Some(Fill::Solid(RED)),
            ..Style::default()
        },
        pressed: Style {
            opacity: Some(0.5),
            ..Style::default()
        },
        motion: Some(Motion { tracks }),
        bindings,
        ..Node::new(1, Content::Box)
    };
    let tree = Tree::standalone(Decoration {
        insets: Insets::default(),
        insets_cases: Vec::new(),
        space: StateSpace::default(),
        root,
    })
    .expect("a tree");
    LiveScenes::of(Arc::new(tree), (24, 24))
}

/// A live cursor of `scenes` counting the left and the right button, shown at (100, 100)
/// from 0 ms, no button held.
fn shown(scenes: LiveScenes) -> LiveCursor {
    let mut cursor = LiveCursor::new(scenes, LiveButtons::of(0b11));
    cursor.appear([100.0, 100.0], &[], at(0));
    cursor
}

/// The look node `node` of `cursor` is drawn with at `t`.
fn look(cursor: &LiveCursor, node: u32, t: MonoTime) -> Look {
    struct Probe<'a>(Option<&'a dyn Animator>, NodeId, RefCell<Option<Look>>);
    impl Animator for Probe<'_> {
        fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
            let drawn = self.0.and_then(|a| a.look(node, target));
            if node == self.1 {
                *self.2.borrow_mut() = Some(drawn.clone().unwrap_or_else(|| target.clone()));
            }
            drawn
        }
    }
    let (revision, animated) = cursor.drawn(t).expect("the cursor shows");
    let probe = Probe(
        animated.as_ref().map(|a| a as &dyn Animator),
        NodeId(node),
        RefCell::new(None),
    );
    let _scene = revision.scene_with(&probe);
    probe.2.into_inner().expect("the node is drawn")
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// 0 is the five buttons; the bits name `BTN_LEFT` to `BTN_EXTRA`, no other.
#[test]
fn a_live_cursor_s_buttons_are_its_bits_or_all_five() {
    let all = LiveButtons::of(0);
    assert!(all.held(&[BTN_LEFT]) && all.held(&[BTN_EXTRA]));
    assert!(!all.held(&[BTN_FORWARD]) && !all.held(&[]));
    let left = LiveButtons::of(0b1);
    assert!(left.held(&[BTN_RIGHT, BTN_LEFT]));
    assert!(!left.held(&[BTN_RIGHT]));
    let extra = LiveButtons::of(0b1_0000);
    assert!(extra.held(&[BTN_EXTRA]) && !extra.held(&[BTN_LEFT]));
}

/// A press anywhere presses every node and a normal release clicks once, no hover asked
/// (J-8432): RELEASE and CLICK both start.
#[test]
fn a_release_clicks_with_no_hover() {
    let mut cursor = shown(ring(
        vec![
            track(Trigger::Release, MotionValue::Rotation(90.0)),
            track(Trigger::Click, MotionValue::Scale(Vec2 { x: 2.0, y: 2.0 })),
        ],
        Vec::new(),
    ));
    assert!(close(look(&cursor, 1, at(50)).opacity, 1.0), "at rest");
    cursor.buttons(&[], &[BTN_LEFT], at(100));
    assert!(
        close(look(&cursor, 1, at(150)).opacity, 0.5),
        "pressed: every node"
    );
    cursor.buttons(&[BTN_LEFT], &[], at(200));
    let released = look(&cursor, 1, at(300));
    assert!(close(released.opacity, 1.0), "at rest again");
    assert!(
        close(released.rotation, 45.0),
        "RELEASE: {}",
        released.rotation
    );
    assert!(close(released.scale.x, 1.5), "CLICK: {}", released.scale.x);
    assert!(cursor.moves(at(300)), "it moves while its tracks run");
    assert!(!cursor.moves(at(1000)), "and asks no frame once they ended");
}

/// Only the edges of none of its buttons and one of them count: a second button does not
/// press again, nor does its release end the press while the first is held.
#[test]
fn a_second_button_does_not_press_again() {
    let mut cursor = shown(ring(
        vec![
            track(
                Trigger::Press,
                MotionValue::Offset(Vec2 { x: 100.0, y: 0.0 }),
            ),
            track(Trigger::Release, MotionValue::Rotation(90.0)),
        ],
        Vec::new(),
    ));
    cursor.buttons(&[], &[BTN_LEFT], at(100));
    cursor.buttons(&[BTN_LEFT], &[BTN_LEFT, BTN_RIGHT], at(150));
    let held = look(&cursor, 1, at(200));
    assert!(
        close(held.offset.x, 50.0),
        "the first press's: {}",
        held.offset.x
    );
    cursor.buttons(&[BTN_LEFT, BTN_RIGHT], &[BTN_RIGHT], at(250));
    let still = look(&cursor, 1, at(300));
    assert!(close(still.opacity, 0.5), "still pressed");
    assert!(
        close(still.rotation, 0.0),
        "no RELEASE yet: {}",
        still.rotation
    );
    cursor.buttons(&[BTN_RIGHT], &[], at(300));
    assert!(close(look(&cursor, 1, at(350)).rotation, 22.5));
}

/// A button outside its set presses nothing.
#[test]
fn a_button_outside_its_set_presses_nothing() {
    let mut cursor = LiveCursor::new(
        ring(
            vec![track(Trigger::Press, MotionValue::Rotation(90.0))],
            Vec::new(),
        ),
        LiveButtons::of(0b1),
    );
    cursor.appear([0.0, 0.0], &[], at(0));
    cursor.buttons(&[], &[BTN_RIGHT], at(100));
    let drawn = look(&cursor, 1, at(200));
    assert!(close(drawn.opacity, 1.0) && close(drawn.rotation, 0.0));
}

/// A cancel (the VT left, the pointer off the outputs, the lock) ends the press with RELEASE
/// alone, no CLICK (J-8432); a press after it clicks again.
#[test]
fn a_cancel_releases_without_a_click() {
    let mut cursor = shown(ring(
        vec![
            track(Trigger::Release, MotionValue::Rotation(90.0)),
            track(Trigger::Click, MotionValue::Scale(Vec2 { x: 2.0, y: 2.0 })),
        ],
        Vec::new(),
    ));
    cursor.buttons(&[], &[BTN_LEFT], at(100));
    cursor.cancelled(at(200));
    let cancelled = look(&cursor, 1, at(300));
    assert!(close(cancelled.opacity, 1.0), "at rest");
    assert!(
        close(cancelled.rotation, 45.0),
        "RELEASE: {}",
        cancelled.rotation
    );
    assert!(
        close(cancelled.scale.x, 1.0),
        "no CLICK: {}",
        cancelled.scale.x
    );
    cursor.moved([100.0, 100.0], at(400));
    cursor.buttons(&[], &[BTN_LEFT], at(500));
    cursor.buttons(&[BTN_LEFT], &[], at(600));
    assert!(
        close(look(&cursor, 1, at(700)).scale.x, 1.5),
        "a CLICK again"
    );
}

/// The press's X follows inside the angle's dead zone (the dead zone is the angle's reading,
/// not the source's: J-8432); the angle keeps the declared value there, then reads the
/// direction from the press point.
#[test]
fn the_press_s_x_moves_inside_the_angle_s_dead_zone() {
    let mut cursor = shown(ring(
        Vec::new(),
        vec![
            bound(
                BindTarget::Rotation,
                BindingSource::Press,
                InputComponent::Angle,
            ),
            bound(BindTarget::OffsetX, BindingSource::Press, InputComponent::X),
        ],
    ));
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    cursor.moved([102.0, 100.0], at(20));
    let near = look(&cursor, 1, at(20));
    assert!(close(near.offset.x, 2.0), "X moves: {}", near.offset.x);
    assert!(
        close(near.rotation, 0.0),
        "the angle stays: {}",
        near.rotation
    );
    cursor.moved([102.0, 110.0], at(30));
    let out = look(&cursor, 1, at(30));
    let want = 10f32.atan2(2.0).to_degrees();
    assert!(close(out.rotation, want), "{} != {want}", out.rotation);
    cursor.moved([101.0, 101.0], at(40));
    let back = look(&cursor, 1, at(40));
    assert!(close(back.rotation, want), "kept in the dead zone");
    assert!(close(back.offset.x, 1.0));
}

/// A ring whose rotation follows the press's angle.
fn press_angle_ring() -> LiveScenes {
    ring(
        Vec::new(),
        vec![bound(
            BindTarget::Rotation,
            BindingSource::Press,
            InputComponent::Angle,
        )],
    )
}

/// Circles `cursor`'s pointer clockwise round its press point (100, 100) at 10 px, from 0 to
/// `degrees` in steps of 30, one each 10 ms from `from` ms; the time of the last step.
fn circle(cursor: &mut LiveCursor, degrees: u32, from: u64) -> u64 {
    let mut ms = from;
    for step in 0..=degrees / 30 {
        let turned = f64::from(step * 30).to_radians();
        cursor.moved(
            [100.0 + 10.0 * turned.cos(), 100.0 + 10.0 * turned.sin()],
            at(ms),
        );
        ms += 10;
    }
    ms - 10
}

/// A press's angle wound past half a turn goes back, at a release and at a cancel, from the
/// turn nearest its declared value (J-8582): wound 1¾ turns clockwise to 630, it starts back
/// at -90, not at 630 (which would spin it back the turns it made).
#[test]
fn a_press_s_angle_goes_back_from_the_turn_nearest_its_declared_value() {
    for cancel in [false, true] {
        let mut cursor = shown(press_angle_ring());
        cursor.buttons(&[], &[BTN_LEFT], at(10));
        let wound = circle(&mut cursor, 630, 20);
        let drawn = look(&cursor, 1, at(wound)).rotation;
        assert!(close(drawn, 630.0), "wound: {drawn}");
        let end = wound + 10;
        if cancel {
            cursor.cancelled(at(end));
        } else {
            cursor.buttons(&[BTN_LEFT], &[], at(end));
        }
        let back = look(&cursor, 1, at(end)).rotation;
        assert!(close(back, -90.0), "cancel {cancel}: back from {back}");
        let rest = look(&cursor, 1, at(end + 3000)).rotation;
        assert!(close(rest, 0.0), "cancel {cancel}: at rest at {rest}");
    }
}

/// Each press reads its angle anew (J-8579, J-8581): a second press, at another point, keeps
/// the declared value inside the dead zone (the first press's last angle is not drawn), then
/// reads the direction from its own point.
#[test]
fn each_press_reads_its_angle_anew() {
    let mut cursor = shown(press_angle_ring());
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    cursor.moved([100.0, 110.0], at(20));
    let first = look(&cursor, 1, at(20)).rotation;
    assert!(close(first, 90.0), "the first press turned: {first}");
    cursor.buttons(&[BTN_LEFT], &[], at(30));
    cursor.moved([200.0, 150.0], at(2000));
    let returned = look(&cursor, 1, at(2000)).rotation;
    assert!(close(returned, 0.0), "back at rest: {returned}");
    cursor.buttons(&[], &[BTN_LEFT], at(2010));
    let pressed = look(&cursor, 1, at(2010)).rotation;
    assert!(close(pressed, 0.0), "the second press: {pressed}");
    cursor.moved([202.0, 151.0], at(2020));
    let near = look(&cursor, 1, at(2020)).rotation;
    assert!(close(near, 0.0), "inside the dead zone: {near}");
    cursor.moved([200.0, 140.0], at(2030));
    let up = look(&cursor, 1, at(2030)).rotation;
    assert!(close(up, -90.0), "the second press's own angle: {up}");
}

/// The pointer's angle (its velocity's direction) turns on across ±180: moving right, down,
/// left and up turns it 0, 90, 180 and 270, not back to -90.
#[test]
fn the_pointer_s_angle_turns_on_across_half_a_turn() {
    let mut cursor = shown(ring(
        Vec::new(),
        vec![bound(
            BindTarget::Rotation,
            BindingSource::Pointer,
            InputComponent::Angle,
        )],
    ));
    let mut p = [100.0, 100.0];
    let mut ms = 0;
    for (step, want) in [
        ([10.0, 0.0], 0.0),
        ([0.0, 10.0], 90.0),
        ([-10.0, 0.0], 180.0),
        ([0.0, -10.0], 270.0),
    ] {
        for _ in 0..15 {
            ms += 10;
            p = [p[0] + step[0], p[1] + step[1]];
            cursor.moved(p, at(ms));
        }
        let drawn = look(&cursor, 1, at(ms)).rotation;
        assert!(close(drawn, want), "{step:?}: {drawn} != {want}");
    }
}

/// The angle drawn is the one read as the input came (J-8433): outputs that draw at other
/// times, in either order, while the velocity's window ages past the turn and after it ran
/// out, draw the same angle, and drawing changes nothing (J-8436).
#[test]
fn the_angle_drawn_is_the_input_s_whatever_time_an_output_draws_at() {
    let mut cursor = shown(ring(
        vec![track(
            Trigger::Press,
            MotionValue::Scale(Vec2 { x: 2.0, y: 2.0 }),
        )],
        vec![bound(
            BindTarget::Rotation,
            BindingSource::Pointer,
            InputComponent::Angle,
        )],
    ));
    // Right for 50 ms, then down for 30: the velocity at the last input turns between.
    let steps = [[10.0, 0.0]; 5].into_iter().chain([[0.0, 10.0]; 3]);
    let mut p = [100.0, 100.0];
    for (i, step) in (1..).zip(steps) {
        p = [p[0] + step[0], p[1] + step[1]];
        cursor.moved(p, at(10 * i));
    }
    cursor.buttons(&[], &[BTN_LEFT], at(80));
    let times = [at(80), at(135), at(400), at(80)];
    let drawn: Vec<Look> = times.iter().map(|t| look(&cursor, 1, *t)).collect();
    let turned = drawn[0].rotation;
    assert!(
        turned > 1.0 && turned < 89.0,
        "between right and down: {turned}"
    );
    for look in &drawn {
        assert!(
            close(look.rotation, turned),
            "{} != {turned}",
            look.rotation
        );
    }
    assert_eq!(drawn[0], drawn[3], "the same time draws the same again");
    let reversed: Vec<Look> = times.iter().rev().map(|t| look(&cursor, 1, *t)).collect();
    assert!(drawn.iter().eq(reversed.iter().rev()));
}

/// Hidden (another cursor shows, or the client hid it), it draws and plays nothing but keeps
/// its press state from the input; shown again it APPEARs from the press state then, with no
/// PRESS of the press it missed.
#[test]
fn it_appears_again_from_the_press_state_then() {
    let mut cursor = shown(ring(
        vec![
            track(Trigger::Appear, MotionValue::Opacity(0.5)),
            track(Trigger::Press, MotionValue::Rotation(90.0)),
        ],
        Vec::new(),
    ));
    assert!(close(look(&cursor, 1, at(100)).opacity, 0.75), "APPEAR");
    cursor.hide();
    assert!(cursor.drawn(at(150)).is_none(), "nothing while hidden");
    cursor.buttons(&[], &[BTN_LEFT], at(200));
    cursor.moved([120.0, 100.0], at(250));
    assert!(cursor.drawn(at(250)).is_none());
    cursor.appear([120.0, 100.0], &[BTN_LEFT], at(300));
    let again = look(&cursor, 1, at(400));
    assert!(
        close(again.opacity, 0.5 * 0.75),
        "pressed, APPEAR: {}",
        again.opacity
    );
    assert!(close(again.rotation, 0.0), "no PRESS: {}", again.rotation);
    cursor.buttons(&[BTN_LEFT], &[], at(500));
    assert!(
        close(look(&cursor, 1, at(600)).opacity, 0.5),
        "released: APPEAR's end"
    );
}

fn timed(duration_ms: u32) -> Animation {
    Animation::Timed {
        duration_ms,
        curve: None,
    }
}

/// A spin back of 200 ms and 400/960 ms a degree along `curve`.
fn spin(curve: Option<Curve>) -> SpinBack {
    SpinBack {
        duration_ms: 200,
        curve,
        ms_per_degree: 400.0 / 960.0,
    }
}

/// How long [`spin`] takes back from `degrees` (rounded, as kokeWM rounds it).
fn spin_ms(degrees: f64) -> u64 {
    (200.0 + degrees.abs() * f64::from(400.0_f32 / 960.0)).round() as u64
}

/// A ring whose rotation follows `source`'s angle, chasing it as `chase` has it and going back
/// as `spin_back` has it.
fn turning_ring(
    source: BindingSource,
    chase: Animation,
    spin_back: Option<SpinBack>,
) -> LiveScenes {
    ring(
        Vec::new(),
        vec![Binding {
            chase,
            spin_back,
            ..bound(BindTarget::Rotation, source, InputComponent::Angle)
        }],
    )
}

fn rotation(cursor: &LiveCursor, t: MonoTime) -> f32 {
    look(cursor, 1, t).rotation
}

/// `degrees` as the turn nearest 0.
fn short_way(degrees: f64) -> f64 {
    degrees - 360.0 * (degrees / 360.0).round()
}

/// A chased press's angle eases toward each reading from the value drawn at its time (a timed
/// chase of 120 ms, linear): the value before at the input, half way 60 ms on, the reading
/// 120 ms on, and no frame asked after; the next reading starts again from where it is.
#[test]
fn a_chased_press_angle_eases_toward_each_reading() {
    let mut cursor = shown(turning_ring(BindingSource::Press, timed(120), None));
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    cursor.moved([100.0, 110.0], at(20));
    assert!(close(rotation(&cursor, at(20)), 0.0), "the value before");
    let half = rotation(&cursor, at(80));
    assert!(close(half, 45.0), "half way: {half}");
    assert!(close(rotation(&cursor, at(140)), 90.0), "the reading");
    assert!(cursor.moves(at(139)) && !cursor.moves(at(140)));
    cursor.moved([90.0, 100.0], at(200));
    assert!(close(rotation(&cursor, at(200)), 90.0), "from where it is");
    let next = rotation(&cursor, at(260));
    assert!(close(next, 135.0), "half way to 180: {next}");
}

/// The chase drawn is a function of the time alone (J-8433): outputs that draw at other times,
/// in either order, draw the same, and drawing changes nothing (J-8436).
#[test]
fn a_chase_draws_the_same_at_a_time_in_any_order() {
    let mut cursor = shown(turning_ring(BindingSource::Press, timed(120), None));
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    cursor.moved([100.0, 110.0], at(20));
    cursor.moved([90.0, 100.0], at(50));
    let times = [at(50), at(80), at(400), at(110), at(50)];
    let drawn: Vec<Look> = times.iter().map(|t| look(&cursor, 1, *t)).collect();
    let moving = drawn[1].rotation;
    assert!(moving > 23.0 && moving < 179.0, "on its way: {moving}");
    assert!(close(drawn[2].rotation, 180.0), "landed");
    assert_eq!(drawn[0], drawn[4], "the same time draws the same again");
    let reversed: Vec<Look> = times.iter().rev().map(|t| look(&cursor, 1, *t)).collect();
    assert!(drawn.iter().eq(reversed.iter().rev()));
}

/// Across the angle's wind-back past ±3240 (12 turns clockwise) the chase goes on from the turn
/// nearest each reading: what is drawn always lags the reading by less than a quarter turn the
/// same way round (it never spins back the turns), though its value winds back with it.
#[test]
fn a_chase_goes_on_across_the_wind_back_without_a_spin() {
    let mut cursor = shown(turning_ring(BindingSource::Press, timed(20), None));
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    let mut before = 0.0;
    let mut wound_back = false;
    for step in 0..=144_u32 {
        let turned = f64::from(step * 30);
        let ms = 20 + 10 * u64::from(step);
        cursor.moved(
            [
                100.0 + 10.0 * turned.to_radians().cos(),
                100.0 + 10.0 * turned.to_radians().sin(),
            ],
            at(ms),
        );
        for dt in 0..10 {
            let drawn = f64::from(rotation(&cursor, at(ms + dt)));
            let behind = short_way(turned - drawn);
            assert!(
                (-1e-3..90.0).contains(&behind),
                "step {step} + {dt} ms: {drawn} for {turned}"
            );
            if dt == 0 && step > 0 {
                assert!(behind > 29.0, "step {step}: it chases, {behind} behind");
            }
            wound_back |= drawn < before - 180.0;
            before = drawn;
        }
    }
    assert!(wound_back, "its value wound back by whole turns");
}

/// m8-stage5-freeze 1.4 (stage 5 amended): a release spins back from the value drawn with all
/// its turns, along its curve (past 0 where its table goes past 1), over its duration and its
/// milliseconds per degree, and asks no frame after (wound 3 turns to 1080: 650 ms).
#[test]
fn a_release_spins_back_from_the_value_drawn_with_all_its_turns() {
    let past = Curve::Lut(Lut::new(&[0.0, 1.05, 1.0]).expect("a table"));
    let mut cursor = shown(turning_ring(
        BindingSource::Press,
        Animation::None,
        Some(spin(Some(past))),
    ));
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    let wound = circle(&mut cursor, 1080, 20);
    assert!(close(rotation(&cursor, at(wound)), 1080.0), "wound");
    let end = wound + 10;
    cursor.buttons(&[BTN_LEFT], &[], at(end));
    let from = rotation(&cursor, at(end));
    assert!(close(from, 1080.0), "from the value drawn: {from}");
    let past = rotation(&cursor, at(end + 325));
    assert!(close(past, -54.0), "past 0 along its curve: {past}");
    assert_eq!(spin_ms(1080.0), 650);
    assert!(close(rotation(&cursor, at(end + 650)), 0.0));
    assert!(cursor.moves(at(end + 649)) && !cursor.moves(at(end + 650)));
}

/// A cancel in the middle of a chase goes back from the value drawn then (no spin back: on the
/// spring from the turn nearest the declared value, still), not from the reading.
#[test]
fn a_cancel_mid_chase_goes_back_from_the_value_drawn() {
    let mut cursor = shown(turning_ring(BindingSource::Press, timed(120), None));
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    cursor.moved([100.0, 110.0], at(20));
    cursor.cancelled(at(80));
    let from = rotation(&cursor, at(80));
    assert!(close(from, 45.0), "from the value drawn: {from}");
    let next = rotation(&cursor, at(90));
    assert!(next < from && next > 0.0, "still, on its way back: {next}");
    assert!(close(rotation(&cursor, at(3000)), 0.0));
    assert!(!cursor.moves(at(3000)));
}

/// A release in the middle of a chase (no spin back) goes back from the chase's value with the
/// chase's rate: on the spring, which the rate carries on first.
#[test]
fn a_release_mid_chase_hands_on_the_chase_s_value_and_rate() {
    let mut cursor = shown(turning_ring(BindingSource::Press, timed(120), None));
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    cursor.moved([100.0, 110.0], at(20));
    cursor.buttons(&[BTN_LEFT], &[], at(80));
    let from = rotation(&cursor, at(80));
    assert!(close(from, 45.0), "the chase's value: {from}");
    let next = rotation(&cursor, at(85));
    assert!(
        next > 47.5,
        "the chase's 750°/s carries it on (48.4; a chase started again at the release: 46.7): {next}"
    );
}

/// Wound 3 turns with a quick chase that lands and a spin back; released 100 ms on (from 1080).
/// The time of the release.
fn wound_and_released(cursor: &mut LiveCursor) -> u64 {
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    let wound = circle(cursor, 1080, 20);
    let end = wound + 100;
    cursor.buttons(&[BTN_LEFT], &[], at(end));
    assert!(close(rotation(cursor, at(end)), 1080.0));
    end
}

/// The spin back from 1080 (650 ms, linear) at `ms` after its start.
fn spun(ms: f64) -> f64 {
    1080.0 * (1.0 - ms / 650.0)
}

/// D7 of the amendment (J-9046): a new press while the value spins back lets the spin back go
/// on (in the press's dead zone too) until the press reads its first angle, which unwinds near
/// the value drawn then (not the value at the press, nor the declared one), the chase starting
/// from there; the spin back draws no more, and the angle is held from there.
#[test]
fn a_new_press_lets_the_spin_back_run_until_its_first_angle_then_chases_from_there() {
    let mut cursor = shown(turning_ring(
        BindingSource::Press,
        timed(20),
        Some(spin(None)),
    ));
    let end = wound_and_released(&mut cursor);
    // At (110, 100), where the circle ended.
    cursor.buttons(&[], &[BTN_LEFT], at(end + 100));
    let pressed = f64::from(rotation(&cursor, at(end + 100)));
    assert!(
        (pressed - spun(100.0)).abs() < 1e-2,
        "spinning on: {pressed}"
    );
    cursor.moved([111.0, 101.0], at(end + 150));
    let near = f64::from(rotation(&cursor, at(end + 200)));
    assert!(
        (near - spun(200.0)).abs() < 1e-2,
        "in the dead zone: {near}"
    );
    // 90° from the press point, near 581.5 then: 450 (near 913.8 at the press: 810).
    cursor.moved([110.0, 110.0], at(end + 300));
    let then = spun(300.0);
    let read = f64::from(rotation(&cursor, at(end + 300)));
    assert!(
        (read - then).abs() < 1e-2,
        "from the spin back's value: {read}"
    );
    let chased = f64::from(rotation(&cursor, at(end + 310)));
    let want = then + (450.0 - then) / 2.0;
    assert!(
        (chased - want).abs() < 1e-2,
        "half way to 450: {chased} != {want}"
    );
    cursor.moved([110.0, 112.0], at(end + 400));
    let held = f64::from(rotation(&cursor, at(end + 450)));
    assert!(
        (held - 450.0).abs() < 1e-2,
        "the press's angle, held: {held}"
    );
}

/// A click (press and release before any angle) during a spin back spins back anew from where
/// it is, over a new duration.
#[test]
fn a_click_during_a_spin_back_spins_back_anew_from_where_it_is() {
    let mut cursor = shown(turning_ring(
        BindingSource::Press,
        timed(20),
        Some(spin(None)),
    ));
    let end = wound_and_released(&mut cursor);
    cursor.buttons(&[], &[BTN_LEFT], at(end + 325));
    let again = end + 335;
    cursor.buttons(&[BTN_LEFT], &[], at(again));
    let from = spun(335.0);
    let drawn = f64::from(rotation(&cursor, at(again)));
    assert!((drawn - from).abs() < 1e-2, "from where it is: {drawn}");
    let ms = spin_ms(from);
    let half = f64::from(rotation(&cursor, at(again + ms / 2)));
    let want = from * (1.0 - (ms / 2) as f64 / ms as f64);
    assert!(
        (half - want).abs() < 1e-2,
        "its new duration: {half} != {want}"
    );
    assert!(cursor.moves(at(again + ms - 1)) && !cursor.moves(at(again + ms)));
}

/// Without a chase or a spin back a new press in the middle of the way back starts from the
/// declared value (today's: the way back is dropped; J-8581).
#[test]
fn without_a_chase_or_spin_back_a_new_press_mid_return_starts_from_the_declared_value() {
    let mut cursor = shown(press_angle_ring());
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    cursor.moved([100.0, 110.0], at(20));
    cursor.buttons(&[BTN_LEFT], &[], at(30));
    let returning = rotation(&cursor, at(60));
    assert!(returning > 1.0, "on its way back: {returning}");
    cursor.buttons(&[], &[BTN_LEFT], at(60));
    let pressed = rotation(&cursor, at(60));
    assert!(close(pressed, 0.0), "the declared value: {pressed}");
    assert!(!cursor.moves(at(61)), "nothing goes back");
}

/// J-9065: after a cancel the pointer's chased angle goes back (no spin back: on the spring,
/// still); when the pointer comes back, its source is on again but its angle starts anew, so the
/// way back goes on until the pointer's velocity reads a first angle (60 px/s), which unwinds
/// near the value drawn then and is chased from there.
#[test]
fn a_pointer_s_chased_angle_after_a_cancel_waits_for_its_first_angle() {
    let cancelled = || {
        let mut cursor = shown(turning_ring(BindingSource::Pointer, timed(120), None));
        cursor.moved([100.0, 110.0], at(10));
        cursor.cancelled(at(70));
        cursor
    };
    let mut back = cancelled();
    let away = cancelled();
    assert!(close(rotation(&back, at(70)), 45.0), "from the chase");
    back.moved([100.0, 111.0], at(300));
    back.moved([100.0, 111.5], at(310));
    for ms in [300, 310, 315] {
        let (drawn, alone) = (rotation(&back, at(ms)), rotation(&away, at(ms)));
        assert!(drawn > 0.5, "{ms}: on its way back: {drawn}");
        assert!(close(drawn, alone), "{ms}: as if away: {drawn} != {alone}");
    }
    back.moved([100.0, 131.0], at(320));
    let then = rotation(&away, at(320));
    assert!(close(rotation(&back, at(320)), then), "from the way back");
    let half = rotation(&back, at(380));
    let want = then + (90.0 - then) / 2.0;
    assert!(close(half, want), "chasing 90: {half} != {want}");
}

/// A chase moves within its binding's slot: it takes no motion of the budget's (census), but
/// asks for frames while it moves.
#[test]
fn a_chase_takes_no_motion_slot() {
    let mut cursor = shown(turning_ring(BindingSource::Press, timed(120), None));
    cursor.buttons(&[], &[BTN_LEFT], at(10));
    cursor.moved([100.0, 110.0], at(20));
    let play = cursor.play.as_ref().expect("it shows");
    assert_eq!(play.motion.census(at(30)), (0, 0));
    assert_eq!(play.motion.bindings(), 1);
    assert!(cursor.moves(at(30)), "it chases");
}
