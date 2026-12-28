// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's overlays against the headless fixture: where one shows and for how long, what
//! of it asks for frames, what ends it, and that nothing else notices it.

use std::time::Duration;

use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_policy::contract::ui::{
    UiAnimation, UiContent, UiFill, UiLength, UiNode, UiNodeId, UiSpring, UiStyle, UiText, UiVec2,
};
use koke_policy::contract::{
    DeclarationKind, DeclarationRefusal, DeclareImage, Overlay, OverlayAnchor, OverlayId,
    PolicyOutputId, RefusedDeclaration, ShowOverlay,
};
use koke_policy::overlay::{MAX_OVERLAYS, MAX_PER_BATCH, OverlayChange};
use koke_time::MonoTime;

use super::PATIENCE;
use crate::app::census_keys::{OSD_OVERLAYS, POLICY_IMAGES_PINNED};
use crate::app::clock::pinned::Pin;
use crate::app::policy::images::ImageKey;
use crate::app::presentation::Redraw;
use crate::app::virtual_outputs::mode;
use crate::input::binding::Crossing;
use crate::input::touch::FingerAction;
use crate::input::{DeviceId, OutputId};
use crate::output::FrameId;
use crate::testkit::client::{ClientToplevel, TestClient, TouchSaid};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;

fn ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

const VOLUME: OverlayId = OverlayId(1);
const LIGHT: OverlayId = OverlayId(2);
const ROOT: UiNodeId = UiNodeId(1);
const BAR: UiNodeId = UiNodeId(2);

fn styled(id: UiNodeId, style: UiStyle) -> UiNode {
    UiNode {
        style: Some(style),
        ..UiNode::new(id)
    }
}

/// A bar `level` long of 100, in a box of 120 by 40, its length on a spring.
fn bar(level: f32) -> UiNode {
    let filled = |width, height| UiStyle {
        width: Some(UiLength::Px(width)),
        height: Some(UiLength::Px(height)),
        fill: Some(UiFill::Solid(0xffff_ffff)),
        ..UiStyle::default()
    };
    UiNode {
        children: vec![UiNode {
            animation: Some(UiAnimation::Spring(UiSpring {
                response: 0.3,
                damping_fraction: 1.0,
            })),
            ..styled(BAR, filled(level, 8.0))
        }],
        ..styled(ROOT, filled(120.0, 40.0))
    }
}

/// [`bar`] with a text, whose width kokeWM asks its worker for: no loop of the fixture's
/// answers it.
fn labelled(text: &str) -> UiNode {
    let mut root = bar(50.0);
    root.children.push(UiNode {
        content: UiContent::Text(UiText::Literal(text.into())),
        ..UiNode::new(UiNodeId(3))
    });
    root
}

/// [`bar`] with an image kokeWM does not hold.
fn with_unknown_image() -> UiNode {
    let mut root = bar(50.0);
    root.children.push(UiNode {
        content: UiContent::ImageKey(vec![7; 32]),
        ..UiNode::new(UiNodeId(4))
    });
    root
}

fn below(tree: UiNode) -> Overlay {
    Overlay {
        tree,
        output: None,
        anchor: OverlayAnchor::Bottom,
        margin: UiVec2 { x: 0.0, y: 20.0 },
        duration_ms: 1000,
    }
}

/// At the outputs' corner, where the [`Desk`]'s window is.
fn over_the_window() -> Overlay {
    Overlay {
        anchor: OverlayAnchor::TopLeft,
        margin: UiVec2 { x: 0.0, y: 0.0 },
        ..below(bar(50.0))
    }
}

fn on(output: OutputId, tree: UiNode) -> Overlay {
    Overlay {
        output: Some(PolicyOutputId(output.0)),
        ..below(tree)
    }
}

/// An output of 800x600 pixels at `scale`, its corner at `x`.
fn frame(x: i32, scale: Scale120) -> OutputFrame {
    let size = Size::new(800, 600).unwrap();
    OutputFrame::new(Point::new(x, 0), size, scale, Transform::Normal).unwrap()
}

/// Two outputs of 800x600 and a client's window on the left one, the pointer over it, at
/// 1000 ms.
struct Desk {
    pin: Pin,
    fixture: Fixture,
    client: TestClient,
    top: ClientToplevel,
}

impl Desk {
    fn new() -> Self {
        let pin = Pin::at(ms(1000));
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let ids = fixture.output_ids();
        fixture.change_outputs(&[
            (ids[0], frame(0, Scale120::ONE)),
            (ids[1], frame(800, Scale120::ONE)),
        ]);
        let mut client = fixture.connect().expect("a client");
        let top = fixture.map_toplevel(&mut client).expect("mapped");
        fixture.pointer_at(10.0, 10.0);
        let mut desk = Self {
            pin,
            fixture,
            client,
            top,
        };
        desk.run();
        desk.fixture.state_mut().take_redraw();
        desk
    }

    fn outputs(&self) -> [OutputId; 2] {
        let ids = self.fixture.output_ids();
        [ids[0], ids[1]]
    }

    /// The policy shows `overlay`, or lets it go, and a loop runs. Why not, if it is refused.
    fn show(
        &mut self,
        id: OverlayId,
        overlay: impl Into<Option<Overlay>>,
    ) -> Option<DeclarationRefusal> {
        let refused = self.batch([(id, overlay.into())]).pop()?;
        assert_eq!(
            (refused.kind, refused.index, refused.declared_id),
            (DeclarationKind::Overlay, 3, Some(id.0))
        );
        refused.reason
    }

    /// The policy shows `overlays`, or lets them go, in one batch, from its fourth command on,
    /// and a loop runs. What of them is refused.
    fn batch(
        &mut self,
        overlays: impl IntoIterator<Item = (OverlayId, Option<Overlay>)>,
    ) -> Vec<RefusedDeclaration> {
        let changes = (overlays.into_iter().zip(3..))
            .map(|((id, overlay), index)| OverlayChange {
                index,
                show: Box::new(ShowOverlay { id, overlay }),
            })
            .collect();
        let refused = self.fixture.state_mut().show_overlays(changes);
        self.run();
        refused
    }

    /// A loop's work.
    fn run(&mut self) {
        self.fixture
            .settle(&mut [&mut self.client])
            .expect("settled");
        self.fixture.state_mut().run_overlays();
    }

    fn run_at(&mut self, t: u64) {
        self.pin.set(ms(t));
        self.run();
    }

    /// Where output `id`'s frame for `t` shows overlays, and how opaque.
    fn shown(&self, id: OutputId, t: u64) -> Vec<((i32, i32), f32)> {
        let shown = self.fixture.state().overlays_on(id, ms(t));
        shown
            .into_iter()
            .map(|o| (o.at.into(), o.opacity))
            .collect()
    }

    /// How long the newest overlay's bar is drawn at `t`.
    fn bar_at(&self, t: u64) -> f64 {
        let osd = &self.fixture.state().osd;
        let shown = osd.overlays.last().expect("an overlay");
        let revision = &shown.now.as_ref().expect("drawn").revision;
        let moved = osd.motion.scene(shown.key, revision, ms(t));
        let scene = moved.as_deref().unwrap_or(revision.scene());
        let bar = (scene.items().iter()).find(|item| item.node.0 == BAR.0);
        bar.expect("the bar").frame.width()
    }

    /// Output `id` draws a frame at `t`: whether it asks for its next one.
    fn frame(&mut self, id: OutputId, t: u64) -> bool {
        self.pin.set(ms(t));
        let state = self.fixture.state_mut();
        let _ = state.scene_at(id, ms(t));
        state.animation_frame_drawn(id, Redraw::Submitted(FrameId(t)));
        state.take_redraw().animating.contains(&id)
    }

    fn live(&self) -> u64 {
        self.fixture.census().count(OSD_OVERLAYS)
    }

    /// The overlays that live, the one behind first.
    fn ids(&self) -> Vec<u32> {
        let osd = &self.fixture.state().osd;
        osd.overlays.iter().map(|shown| shown.id.0).collect()
    }
}

/// The corner of a 120x40 overlay 20 px above the bottom of an 800x600 output's middle.
const AT: (i32, i32) = (340, 540);

#[test]
fn an_overlay_comes_stays_and_goes_by_itself() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    assert_eq!(desk.show(VOLUME, below(bar(50.0))), None);
    let asked = desk.fixture.state_mut().take_redraw();
    assert!(asked.damage_of(left).is_some(), "the pointer's output");
    assert!(asked.damage_of(right).is_none());
    assert_eq!(desk.shown(left, 1060), [(AT, 0.5)], "coming");
    assert_eq!(desk.shown(left, 1500), [(AT, 1.0)]);
    assert_eq!(desk.shown(left, 2100), [(AT, 0.5)], "going");
    assert_eq!(desk.shown(left, 2200), []);
    assert_eq!(desk.shown(right, 1500), []);

    desk.run_at(2199);
    assert_eq!(desk.live(), 1);
    desk.run_at(2200);
    assert_eq!(desk.live(), 0);
    let state = desk.fixture.state();
    assert_eq!(state.overlays_deadline(), None);
    assert!(state.osd.overlays.is_empty());
}

/// It asks for frames as it comes, moves and goes; while it rests the loop sleeps until its
/// time is over.
#[test]
fn an_overlay_at_rest_asks_for_no_frame() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    desk.show(VOLUME, below(bar(50.0)));
    desk.fixture.state_mut().take_redraw();
    assert!(desk.frame(left, 1010));
    assert!(desk.frame(left, 1110));
    assert!(!desk.frame(left, 1130), "it rests");
    desk.run_at(1200);
    assert!(!desk.fixture.state().redraw_pending());
    let deadline = |desk: &Desk| desk.fixture.state().policy_deadline();
    assert_eq!(deadline(&desk), Some(ms(2000)), "its time is over then");
    desk.run_at(2000);
    let asked = desk.fixture.state_mut().take_redraw();
    assert!(
        asked.damage_of(left).is_some(),
        "the first frame of its end"
    );
    assert_eq!(deadline(&desk), Some(ms(2200)));
    assert!(desk.frame(left, 2010));
    assert!(desk.frame(left, 2190));
    assert!(!desk.frame(left, 2201), "the frame without it is the last");
    desk.run_at(2201);
    assert_eq!(deadline(&desk), None);
}

/// Shown again it stays where it is, whole, its values moving on from what is drawn, and its
/// time begins anew.
#[test]
fn an_overlay_shown_again_changes_in_place() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    desk.show(VOLUME, below(bar(20.0)));
    desk.run_at(1900);
    desk.show(VOLUME, below(bar(80.0)));
    assert_eq!(desk.live(), 1);
    assert_eq!(desk.shown(left, 1900), [(AT, 1.0)]);
    assert_eq!(desk.bar_at(1900), 20.0, "no jump");
    assert!(desk.frame(left, 1910), "it moves");
    let on_its_way = desk.bar_at(2000);
    assert!(20.0 < on_its_way && on_its_way < 80.0, "{on_its_way}");
    desk.run_at(2890);
    assert_eq!(desk.bar_at(2890), 80.0);
    assert_eq!(desk.shown(left, 2890), [(AT, 1.0)], "past its first time");
    assert_eq!(desk.shown(left, 3100), []);

    // While it goes, it comes back from where it is.
    desk.run_at(3000);
    desk.show(VOLUME, below(bar(80.0)));
    let [(_, opacity)] = desk.shown(left, 3000)[..] else {
        panic!("it shows");
    };
    assert!(0.0 < opacity && opacity < 1.0, "{opacity}");
    assert_eq!(desk.shown(left, 3200), [(AT, 1.0)]);
}

/// Each has its own place in the order: the one that came last is in front.
#[test]
fn overlays_lie_over_each_other_in_the_order_they_came() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    let top = Overlay {
        anchor: OverlayAnchor::Top,
        ..below(bar(10.0))
    };
    desk.show(VOLUME, below(bar(50.0)));
    desk.show(LIGHT, top);
    desk.show(VOLUME, below(bar(60.0)));
    let at: Vec<_> = (desk.shown(left, 1500).into_iter())
        .map(|(at, _)| at)
        .collect();
    assert_eq!(at, [(340, 20), AT]);
}

/// A text's width comes from the text worker: until it is known the overlay shows what it
/// showed, never the text cut to nothing; past its patience it shows what it can.
#[test]
fn a_text_not_measured_yet_leaves_the_last_picture() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    let patience = u64::try_from(PATIENCE.as_millis()).unwrap();
    desk.show(VOLUME, below(labelled("42")));
    assert_eq!(desk.shown(left, 1010), [], "nothing of it yet");
    let deadline = desk.fixture.state().overlays_deadline();
    assert_eq!(deadline, Some(ms(1000 + patience)));
    desk.run_at(1000 + patience);
    assert_eq!(desk.shown(left, 1000 + patience), [(AT, 0.0)], "it begins");
    let revision = |desk: &Desk| {
        let shown = desk.fixture.state().osd.overlays[0].now.as_ref();
        shown.expect("drawn").revision.id()
    };
    let before = revision(&desk);
    desk.run_at(1500);
    desk.show(VOLUME, below(labelled("43")));
    desk.run_at(1540);
    desk.show(VOLUME, below(labelled("44")));
    assert_eq!(revision(&desk), before);
    // The first one that waits decides, whatever comes after it.
    desk.run_at(1500 + patience);
    assert_ne!(revision(&desk), before);
}

#[test]
fn the_policy_ends_one_at_once_or_moves_it_to_another_output() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    desk.show(VOLUME, below(bar(50.0)));
    desk.run_at(1500);
    desk.fixture.state_mut().take_redraw();
    desk.show(VOLUME, on(right, bar(50.0)));
    let asked = desk.fixture.state_mut().take_redraw();
    for id in [left, right] {
        assert!(asked.damage_of(id).is_some(), "{id:?}: it left, or came");
    }
    assert_eq!(desk.shown(left, 1500), []);
    assert_eq!(desk.shown(right, 1500), [(AT, 1.0)]);

    desk.show(VOLUME, None);
    assert!(desk.fixture.state().redraw_pending());
    assert_eq!(desk.shown(right, 1600), [(AT, 0.5)]);
    desk.run_at(1700);
    assert_eq!(desk.live(), 0);
    desk.show(LIGHT, None);
    assert_eq!(desk.live(), 0, "one that is not shown");
}

#[test]
fn a_fifth_overlay_and_what_kokewm_does_not_take_are_refused() {
    let mut desk = Desk::new();
    for n in 0..MAX_OVERLAYS as u32 {
        assert_eq!(desk.show(OverlayId(n), below(bar(50.0))), None);
    }
    let fifth = OverlayId(9);
    let too_many = Some(DeclarationRefusal::Budget);
    assert_eq!(desk.show(fifth, below(bar(50.0))), too_many);
    assert_eq!(desk.live(), MAX_OVERLAYS as u64);
    assert_eq!(desk.show(OverlayId(0), below(bar(60.0))), None, "again");
    let unknown = desk.show(OverlayId(0), below(with_unknown_image()));
    assert_eq!(unknown, Some(DeclarationRefusal::UnknownImage));
    desk.run_at(2300);
    assert_eq!(desk.live(), 0);
    assert_eq!(desk.show(fifth, below(bar(50.0))), None);
}

/// One the policy lets go leaves its room to the next as soon as nothing of it is left to see:
/// at once if it was not drawn yet, else once it has faded out.
#[test]
fn an_overlay_that_is_over_leaves_its_room_to_the_next() {
    let mut desk = Desk::new();
    let shown = |n: u32| (OverlayId(n), Some(below(bar(50.0))));
    let let_go = |n: u32| (OverlayId(n), None);
    let refused = desk.batch([shown(1), shown(2), shown(3), shown(4), let_go(1), shown(5)]);
    assert_eq!(refused, []);
    assert_eq!(desk.ids(), [2, 3, 4, 5]);

    desk.pin.set(ms(1500));
    let refused = desk.batch([let_go(2), shown(6)]);
    let [refused] = &refused[..] else {
        panic!("one of them: {refused:?}");
    };
    assert_eq!(
        (refused.index, refused.declared_id, refused.reason),
        (4, Some(6), Some(DeclarationRefusal::Budget)),
        "it still fades"
    );
    // It is gone, though no loop has run since.
    desk.pin.set(ms(1700));
    assert_eq!(desk.batch([shown(6)]), []);
    assert_eq!(desk.ids(), [3, 4, 5, 6]);
}

/// A batch's first 64 are read, whatever they do; the others are refused, unread.
#[test]
fn a_batch_of_more_overlays_than_are_read_has_the_rest_refused() {
    let mut desk = Desk::new();
    let again = (0..MAX_PER_BATCH).map(|n| (VOLUME, Some(below(bar(n as f32)))));
    let past = [(LIGHT, Some(below(with_unknown_image()))), (VOLUME, None)];
    let refused = desk.batch(again.chain(past));
    let told: Vec<_> = (refused.iter())
        .map(|r| (r.kind, r.index as usize - 3, r.declared_id, r.reason))
        .collect();
    let kind = DeclarationKind::Overlay;
    let budget = Some(DeclarationRefusal::Budget);
    assert_eq!(
        told,
        [
            (kind, MAX_PER_BATCH, Some(LIGHT.0), budget),
            (kind, MAX_PER_BATCH + 1, Some(VOLUME.0), budget),
        ]
    );
    assert_eq!(desk.live(), 1, "it was not let go");
    assert_eq!(desk.bar_at(1500), (MAX_PER_BATCH - 1) as f64);
}

/// Behind the lock nothing shows, and nothing comes back at the unlock.
#[test]
fn the_lock_ends_the_overlays_and_lets_none_in() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    desk.show(VOLUME, below(bar(50.0)));
    let mut locker = desk.fixture.connect().expect("a client");
    locker.lock_session().expect("a lock");
    desk.fixture.roundtrip(&mut locker).expect("settled");
    assert!(desk.fixture.state().session_locked());
    assert_eq!(desk.shown(left, 1010), [], "before the loop ends it");
    desk.run_at(1010);
    assert_eq!(desk.live(), 0);
    for tree in [bar(50.0), with_unknown_image()] {
        assert_eq!(desk.show(LIGHT, below(tree)), None, "no refusal");
        assert_eq!(desk.live(), 0);
    }

    for id in [left, right] {
        desk.fixture.state_mut().lock_frame_shown(id);
    }
    desk.fixture.roundtrip(&mut locker).expect("settled");
    locker.unlock_session().expect("an unlock");
    desk.fixture.roundtrip(&mut locker).expect("settled");
    assert!(!desk.fixture.state().session_locked());
    desk.run_at(1020);
    assert_eq!(desk.shown(left, 1020), []);
}

#[test]
fn an_overlay_goes_with_its_output_and_shows_on_none_that_is_off() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    desk.show(VOLUME, on(right, bar(50.0)));
    assert_eq!(desk.shown(right, 1500).len(), 1);
    desk.fixture.remove_output(right);
    desk.run();
    assert_eq!(desk.live(), 0);
    assert_eq!(desk.show(VOLUME, on(right, bar(50.0))), None, "unknown now");
    assert_eq!(desk.live(), 0);
    desk.fixture.state_mut().outputs.set_lit(left, false);
    desk.show(VOLUME, on(left, bar(50.0)));
    desk.show(VOLUME, below(bar(50.0)));
    assert_eq!(desk.live(), 0, "no output is lit");
}

/// What would show nowhere is not refused either for want of room or for what it holds.
#[test]
fn an_overlay_for_an_output_that_is_off_is_not_refused() {
    let mut desk = Desk::new();
    let [_, right] = desk.outputs();
    for n in 0..MAX_OVERLAYS as u32 {
        assert_eq!(desk.show(OverlayId(n), below(bar(50.0))), None);
    }
    desk.fixture.state_mut().outputs.set_lit(right, false);
    for tree in [bar(50.0), with_unknown_image()] {
        assert_eq!(desk.show(OverlayId(9), on(right, tree)), None);
    }
    assert_eq!(desk.live(), MAX_OVERLAYS as u64);
}

/// The user does not see a virtual output (ADR-051): with the pointer on one an overlay shows
/// on a monitor, and one for it shows nowhere, which is no mistake of the policy's.
#[test]
fn no_overlay_shows_on_a_virtual_output() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    let mode = mode(1280, 720, 60).expect("a mode");
    let state = desk.fixture.state_mut();
    state.want_virtual_output(mode).expect("room");
    let made = desk.fixture.follow_virtual_outputs()[0];
    desk.fixture
        .state_mut()
        .cross_on_a_binding(Crossing::Pointer);
    assert_eq!(desk.fixture.state().pointer_output(), Some(made));

    assert_eq!(desk.show(VOLUME, below(bar(50.0))), None);
    assert_eq!(desk.shown(made, 1500), []);
    assert_eq!(desk.shown(left, 1500), [(AT, 1.0)]);
    for tree in [bar(50.0), with_unknown_image()] {
        assert_eq!(desk.show(LIGHT, on(made, tree)), None);
    }
    assert_eq!(desk.live(), 1);
}

/// One that was to go to another output goes with that output, though it is still drawn on the
/// one it leaves: it fades there from then on, and does not stay for the time it was to have.
#[test]
fn an_overlay_goes_with_the_output_it_was_to_go_to() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    desk.show(VOLUME, on(left, bar(50.0)));
    desk.run_at(1500);
    desk.show(VOLUME, on(right, labelled("42")));
    desk.fixture.remove_output(right);
    desk.run();
    assert_eq!(desk.shown(left, 1500), [(AT, 1.0)]);
    assert_eq!(desk.shown(left, 1600), [(AT, 0.5)], "going");
    desk.run_at(1700);
    assert_eq!(desk.live(), 0);
}

/// One shown again on another output goes there, though the output it leaves goes before the text
/// it is to show is measured.
#[test]
fn a_showing_that_waits_outlives_the_output_it_leaves() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    let patience = u64::try_from(PATIENCE.as_millis()).unwrap();
    desk.show(VOLUME, on(right, bar(50.0)));
    desk.run_at(1500);
    desk.show(VOLUME, on(left, labelled("42")));
    desk.fixture.remove_output(right);
    desk.run();
    assert_eq!(desk.live(), 1);
    desk.run_at(1500 + patience);
    assert_eq!(desk.shown(left, 1900), [(AT, 1.0)]);
}

/// What an overlay lacks a texture for holds its new pictures back for its patience once, not
/// again with every showing.
#[test]
fn an_overlay_that_lacks_something_shows_its_new_values_in_time() {
    let mut desk = Desk::new();
    let patience = u64::try_from(PATIENCE.as_millis()).unwrap();
    let drawn = |desk: &mut Desk, lacks: bool| {
        let osd = &mut desk.fixture.state_mut().osd;
        let drawn = osd.overlays[0].now.as_mut().expect("drawn");
        drawn.incomplete = lacks;
    };
    desk.show(VOLUME, below(bar(10.0)));
    desk.run_at(1500);
    desk.show(VOLUME, below(bar(20.0)));
    drawn(&mut desk, true);
    let waits = |desk: &Desk, t: u64| {
        let osd = &desk.fixture.state().osd;
        osd.overlays[0].now.as_ref().expect("drawn").waits(ms(t))
    };
    for t in (1533..1500 + patience).step_by(33) {
        desk.run_at(t);
        assert!(waits(&desk, t), "{t}");
        desk.show(VOLUME, below(bar(30.0)));
    }
    assert!(!waits(&desk, 1500 + patience), "a key held down");
    drawn(&mut desk, false);
    desk.run_at(1700);
    desk.show(VOLUME, below(bar(40.0)));
    drawn(&mut desk, true);
    assert!(waits(&desk, 1700 + patience - 1), "its patience is back");
}

/// The images an overlay draws stay in the store while it does, those of the nodes that fade out
/// of it too.
#[test]
fn an_overlay_holds_the_images_it_draws() {
    let mut desk = Desk::new();
    let rgba = vec![255; 4];
    let key = ImageKey::of(1, 1, 120, &rgba).as_bytes().to_vec();
    let image = DeclareImage {
        key: key.clone(),
        width: 1,
        height: 1,
        scale120: 120,
        rgba,
    };
    let images = desk.fixture.state_mut().policy.images_mut();
    images.declare(image).unwrap();
    let pinned = |desk: &mut Desk| {
        desk.fixture.state_mut().trim_policy_images();
        desk.fixture.census().count(POLICY_IMAGES_PINNED)
    };
    let mut with_icon = bar(50.0);
    with_icon.children.push(UiNode {
        content: UiContent::ImageKey(key),
        animation: with_icon.children[0].animation.clone(),
        ..styled(UiNodeId(4), UiStyle::default())
    });
    desk.show(VOLUME, below(with_icon));
    assert_eq!(pinned(&mut desk), 1);
    desk.run_at(1500);
    desk.show(VOLUME, below(bar(50.0)));
    assert_eq!(pinned(&mut desk), 1, "it fades out");
    desk.run_at(2400);
    assert_eq!((pinned(&mut desk), desk.live()), (0, 1), "it is gone");
}

/// An output of another scale or size draws it at its place there.
#[test]
fn an_overlay_follows_its_outputs_scale() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    desk.show(VOLUME, below(bar(50.0)));
    let doubled = frame(0, Scale120::from_wire(240).unwrap());
    desk.fixture.change_output_of(left, doubled);
    // 400x300 logical px: 140 and 240 of them.
    assert_eq!(desk.shown(left, 1500), [((280, 480), 1.0)]);
}

/// The pointer, the keyboard and the windows' area are as without it.
#[test]
fn nothing_but_the_eye_notices_an_overlay() {
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    let of_the_window = Some(desk.top.into());
    let usable = |desk: &Desk| desk.fixture.state().outputs.get(left).map(|o| o.usable);
    let area = usable(&desk);
    desk.show(VOLUME, over_the_window());
    assert_eq!(desk.shown(left, 1500), [((0, 0), 1.0)]);
    desk.fixture.pointer_at(12.0, 12.0);
    desk.fixture.button(BTN_LEFT, true);
    desk.fixture.button(BTN_LEFT, false);
    desk.run();
    assert_eq!(desk.client.pointer_focus(), of_the_window);
    assert_eq!(desk.client.keyboard_focus(), of_the_window);
    assert_eq!(usable(&desk), area);
    let scene = desk.fixture.state_mut().scene_at(left, ms(1500));
    assert!(scene.overlays.is_empty(), "nothing a capture shows");
}

/// A finger that comes down on one is on the window beneath, and stays there as it ends.
#[test]
fn a_finger_goes_through_an_overlay() {
    const PANEL: DeviceId = DeviceId(5);
    let mut desk = Desk::new();
    let [left, _] = desk.outputs();
    desk.fixture.plug_touch_screen(PANEL);
    desk.run();
    desk.client.take_touch().expect("the fingers");
    desk.run();
    desk.show(VOLUME, over_the_window());
    assert_eq!(desk.shown(left, 1500), [((0, 0), 1.0)]);
    // The screen spans both outputs.
    let there = FingerAction::Down([10.0 / 1600.0, 10.0 / 600.0]);
    desk.fixture.finger(PANEL, there);
    desk.run();
    let down = TouchSaid::Down(0, Some(desk.top.into()), 10.0, 10.0);
    assert_eq!(desk.client.take_touch_events(), [down, TouchSaid::Frame]);

    desk.run_at(5000);
    assert_eq!(desk.live(), 0, "it is over");
    desk.fixture.finger(PANEL, FingerAction::Up);
    desk.run();
    let up = [TouchSaid::Up(0), TouchSaid::Frame];
    assert_eq!(desk.client.take_touch_events(), up);
}

/// They outlive their host, but not the policy's handover by hand.
#[test]
fn a_handover_by_hand_ends_the_overlays_and_a_host_that_goes_does_not() {
    let mut desk = Desk::new();
    desk.show(VOLUME, below(bar(50.0)));
    desk.fixture.state_mut().policy_given_up();
    desk.run();
    assert_eq!(desk.live(), 1, "it has its time");
    desk.fixture.state_mut().toggle_policy_fallback();
    desk.run();
    assert_eq!(desk.live(), 0);
}

/// A thousand overlays shown, changed and ended leave nothing behind.
#[test]
fn overlays_shown_a_thousand_times_leave_nothing() {
    let mut desk = Desk::new();
    let [left, right] = desk.outputs();
    let ids = |desk: &Desk| desk.fixture.state().ui_paint.ids_len();
    let before = ids(&desk);
    for n in 0..1000_u64 {
        let t = 2000 + 1000 * n;
        desk.pin.set(ms(t));
        let id = OverlayId((n % 3) as u32);
        let output = if n % 2 == 0 { left } else { right };
        desk.show(id, on(output, bar((n % 100) as f32)));
        desk.run_at(t + 50);
        desk.show(id, below(bar((n % 70) as f32)));
        desk.show(id, None);
        desk.run_at(t + 400);
        assert_eq!(desk.live(), 0, "round {n}");
    }
    let state = desk.fixture.state();
    assert_eq!(state.osd.motion.counts().moving, 0);
    assert_eq!(ids(&desk), before);
}
