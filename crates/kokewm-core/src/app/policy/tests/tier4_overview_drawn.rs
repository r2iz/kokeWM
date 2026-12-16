// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the declared overview modes end to end (O2 and O3 joined; m7-plan 4.6, 4.9, 4.11):
//! KO's sample as a host of the fourth stage declares it (`tier4_overview_open`'s setup: four
//! groups on a row, window `a` in group 1, `b` in group 2), each of its four modes opened by
//! its binding and drawn by the render path: the grid's tiles and the cards from thumbnails,
//! the row's faces on the cube's path nearest first, the windows in place as fx's (each at its alpha: K6).
//! Hover and clicks go by the frame drawn (never one evaluated since, nor the last open's),
//! and what was drawn goes with a device loss, a downgrade, the budget's withdrawal of a path
//! and a close.

use koke_geom::{OutputPhysical, Point};
use koke_policy::contract::{Command, DeclareOverview, GroupId as PolicyGroupId};

use super::tier4_overview_open::{Open, later, mode};
use crate::app::effects::Effect;
use crate::app::overview::{Mode, Phase};
use crate::app::policy::bridge::policy_window;
use crate::elements::declared::{NodeContent, SceneDeclared};
use crate::elements::scene::SceneSnapshot;
use crate::testkit::input_codes::{BTN_LEFT, KEY_ESC, KEY_LEFTALT, KEY_TAB};
use crate::wm::WindowId;

/// The sample's mode 4 with a node for each window (the sample's has one of no item, which
/// gives fx no window to emphasize) and no background (the SDK's default, opaque black, would
/// hide the windows in place).
fn in_place_for_each() -> DeclareOverview {
    let mut declare = mode(4);
    let body = declare.body.as_mut().expect("a body");
    body.nodes[0].for_each = true;
    body.background = 0;
    declare
}

/// The sample with mode 4 drawing a node for each window.
fn sample() -> Open {
    Open::with(vec![mode(1), mode(2), mode(3), in_place_for_each()], false)
}

/// Window `b` joins group 1, which the output shows: both windows show (in place, the chosen
/// one whole and the other dimmed).
fn both_shown(o: &mut Open) {
    let b = o.windows[1].0;
    o.hosted.send(vec![Command::SetGroup {
        id: policy_window(b),
        group: Some(PolicyGroupId(1)),
    }]);
}

fn declared(scene: &SceneSnapshot) -> &SceneDeclared {
    scene.declared.as_ref().expect("the declared mode drawn")
}

/// The windows a node draws (its thumbnails' or its face's), front to back.
fn node_windows(content: &NodeContent) -> Vec<smithay::desktop::Window> {
    match content {
        NodeContent::Thumbnails { windows, .. } => {
            windows.iter().map(|w| w.window.clone()).collect()
        }
        NodeContent::Face { windows, .. } => windows.iter().map(|w| w.window.clone()).collect(),
    }
}

fn window_of(o: &Open, id: WindowId) -> smithay::desktop::Window {
    o.hosted
        .fixture
        .state()
        .windows()
        .get(id)
        .expect("mapped")
        .window()
        .clone()
}

/// The centre of item `item`'s node in the open mode's frame evaluated last.
fn centre(o: &Open, item: usize) -> Point<f64, OutputPhysical> {
    let output = o.hosted.fixture.output_id();
    let open = (o.hosted.fixture.state())
        .open_declared(output)
        .expect("open");
    let node = (open.frame.as_ref().expect("a frame").draws().iter())
        .find(|n| n.item.is_some_and(|(i, _)| i == item))
        .expect("the item's node");
    let c = node.quad.corners();
    Point::new((c[0].x() + c[2].x()) / 2.0, (c[0].y() + c[2].y()) / 2.0)
}

/// Mode 1 (a group grid) opened by its binding draws a tile for each of the four groups from
/// their windows' thumbnails, nearest first: group 1's holds `a`, group 2's `b`, each tile a
/// quarter of the output (its map), cut at the output (its clip); the chosen tile whole, the
/// others at the item value's 0.6. The output needs frames while it opens, and none once it
/// is still (its driven values rest).
#[test]
fn the_sample_s_grid_draws_its_tiles_from_thumbnails() {
    let mut o = sample();
    let (a, b) = (o.windows[0].0, o.windows[1].0);
    let output = o.fixture().output_id();
    o.super_e();
    assert_eq!(o.shown(), Some((Mode::Declared(1), output)));
    let opening = o.frame(later(0));
    assert!(opening.declared.is_some(), "drawn while it opens");
    assert!(o.fixture().state().output_animating(output), "it moves");
    o.step(later(3000));
    let _ = o.frame(later(3000));
    let scene = o.frame(later(8000));
    assert!(!o.fixture().state().output_animating(output), "still");
    let drawn = declared(&scene);
    assert_eq!(drawn.nodes.len(), 4, "a tile per group");
    assert!(drawn.background.is_some());
    let frame = o
        .fixture()
        .state()
        .output_frame(output)
        .expect("the output");
    let size = frame.physical_size();
    let (w, h) = (f64::from(size.w()), f64::from(size.h()));
    let mut held = Vec::new();
    for node in &drawn.nodes {
        assert!(matches!(
            node.content,
            NodeContent::Thumbnails { panels: true, .. }
        ));
        assert_eq!(node.clip.width(), w, "cut at the output");
        assert_eq!(node.clip.height(), h);
        let rows = node.map.rows();
        assert!((rows[0][0] - 0.25).abs() < 1e-9, "a quarter: {rows:?}");
        held.push((node_windows(&node.content), node.tint));
    }
    let tile_of = |id: WindowId| {
        let window = window_of(&o, id);
        held.iter()
            .find(|(windows, _)| windows.contains(&window))
            .map(|(_, tint)| *tint)
            .expect("a tile holds it")
    };
    assert_eq!(tile_of(a), [1.0, 1.0, 1.0, 1.0], "group 1, chosen");
    let other = tile_of(b);
    assert!((other[0] - 0.6).abs() < 1e-6, "group 2 at 0.6: {other:?}");
    assert_eq!(held.iter().filter(|(w, _)| w.is_empty()).count(), 2);
}

/// Mode 2 (a group row, the cube's shape) opened by its pointer entry draws faces on the
/// cube's path, nearest first: group 1's face (turned to the viewer: depth −1) first, with
/// `a` live on it.
#[test]
fn the_sample_s_row_draws_its_faces_nearest_first() {
    let mut o = sample();
    let a = o.windows[0].0;
    let output = o.fixture().output_id();
    o.pointer_entry();
    assert_eq!(o.shown(), Some((Mode::Declared(2), output)));
    let scene = o.frame(later(1000));
    let drawn = declared(&scene);
    assert!(drawn.nodes.len() >= 2, "{} faces", drawn.nodes.len());
    for node in &drawn.nodes {
        assert!(matches!(node.content, NodeContent::Face { .. }), "a face");
    }
    let nearest = node_windows(&drawn.nodes[0].content);
    assert_eq!(nearest, [window_of(&o, a)], "group 1's face, nearest");
    let open = o.fixture().state().open_declared(output).expect("open");
    let evaluated = open.frame.as_ref().expect("a frame").draws();
    let depths: Vec<f64> = evaluated.iter().map(|n| n.depth).collect();
    assert!(
        depths.windows(2).all(|d| d[0] >= d[1]),
        "far to near: {depths:?}"
    );
}

/// Mode 3 (the output's windows, held) opened by Alt+Tab draws a card for each window from its
/// thumbnail; letting Alt go asks for the chosen window with the mode's id (`Activate.mode`),
/// and once the mode closed nothing is drawn.
#[test]
fn the_sample_s_cards_draw_each_window_from_its_thumbnail() {
    let mut o = sample();
    let output = o.fixture().output_id();
    o.alt_and(KEY_TAB);
    assert_eq!(o.shown(), Some((Mode::Declared(3), output)));
    let scene = o.frame(later(1000));
    let drawn = declared(&scene);
    assert_eq!(drawn.nodes.len(), 2, "a card per window");
    for node in &drawn.nodes {
        let NodeContent::Thumbnails { windows, .. } = &node.content else {
            panic!("a card from its thumbnail");
        };
        assert_eq!(windows.len(), 1);
    }
    o.fixture().key(KEY_LEFTALT, false);
    let request = o.request();
    assert!(matches!(
        request.kind,
        koke_policy::contract::RequestKind::Activate {
            mode: Some(koke_policy::contract::OverviewModeId(3)),
            ..
        }
    ));
    o.step(later(6000));
    assert_eq!(o.phase(), Phase::Inactive);
    let scene = o.frame(later(6100));
    assert!(scene.declared.is_none(), "nothing once it closed");
}

/// Mode 4 (the windows in place) draws nothing in the scene (no node, no background) and dims
/// the windows through fx's windows in place, each at its node's alpha (its frame gives every
/// window 1 − 0.5·OPEN: both at 0.5 at OPEN 1, none whole in front; K6 of judgment-log 142,
/// where today's emphasis showed the first whole); once it closed, the windows are as they were.
#[test]
fn the_sample_s_windows_in_place_are_fx_s() {
    let mut o = sample();
    both_shown(&mut o);
    let output = o.fixture().output_id();
    o.alt_and(KEY_ESC);
    assert_eq!(o.shown(), Some((Mode::Declared(4), output)));
    let scene = o.frame(later(10));
    let drawn = declared(&scene);
    assert!(drawn.nodes.is_empty() && drawn.background.is_none());
    let in_place = (o.fixture().state().fx.in_place().cloned()).expect("windows in place");
    assert_eq!(in_place.front, None, "no window whole");
    let alphas: Vec<(WindowId, f64)> = in_place.alphas.into_iter().collect();
    assert_eq!(alphas.len(), 2, "both windows dimmed: {alphas:?}");
    assert!(
        alphas.iter().all(|(_, a)| (a - 0.5).abs() < 1e-9),
        "{alphas:?}"
    );
    o.fixture().state_mut().cancel_overview();
    let _ = o.frame(later(20));
    assert_eq!(o.fixture().state().fx.in_place(), None);
}

/// Hover goes by the frame drawn: a frame evaluated but not drawn chooses nothing under the
/// pointer; once drawn, the pointer over item 2's tile chooses it, and a click there shows
/// its group.
#[test]
fn hover_goes_by_the_frame_drawn_not_one_evaluated() {
    let mut o = sample();
    let output = o.fixture().output_id();
    o.super_e();
    o.step(later(3000));
    o.fixture()
        .state_mut()
        .declared_overview_frame_at(output, later(3000));
    let p = centre(&o, 2);
    o.fixture().pointer_at(p.x(), p.y());
    assert_eq!(o.choice(), Some(0), "no frame drawn yet");
    let _ = o.frame(later(3000));
    o.fixture().pointer_at(p.x() + 1.0, p.y());
    assert_eq!(o.choice(), Some(2), "hovered on the frame drawn");
    o.fixture().button(BTN_LEFT, true);
    o.fixture().button(BTN_LEFT, false);
    let request = o.request();
    assert!(matches!(
        request.kind,
        koke_policy::contract::RequestKind::ActivateGroup {
            group: koke_policy::contract::GroupId(3),
            ..
        }
    ));
}

/// A mode opened again before a frame drew it hits nothing of the last open's frame.
#[test]
fn a_mode_opened_again_hits_nothing_of_the_last_open() {
    let mut o = sample();
    o.super_e();
    o.step(later(3000));
    let _ = o.frame(later(3000));
    let p = centre(&o, 2);
    o.fixture().state_mut().cancel_overview();
    o.step(later(9000));
    assert_eq!(o.phase(), Phase::Inactive);
    o.super_e();
    o.step(later(12000));
    o.fixture().pointer_at(p.x(), p.y());
    assert_eq!(o.choice(), Some(0), "nothing drawn of this open yet");
}

/// ADR-021, ADR-027 decision 9: a device loss in the middle of an open mode ends it
/// (`End::Rebuilt`) and gives the input back; what was drawn of it goes (its hits, fx's
/// windows in place), and the next frame draws none.
#[test]
fn a_device_loss_mid_open_drops_what_was_drawn() {
    let mut o = sample();
    both_shown(&mut o);
    let output = o.fixture().output_id();
    o.alt_and(KEY_ESC);
    let _ = o.frame(later(10));
    assert!(o.fixture().state().declared_overview_hits(output).is_some());
    assert!(o.fixture().state().fx.in_place().is_some());
    o.fixture().state_mut().effects_device_lost();
    assert_eq!(o.phase(), Phase::Inactive);
    assert!(!o.fixture().state().overview_owns_keyboard());
    assert!(o.fixture().state().declared_overview_hits(output).is_none());
    assert_eq!(o.fixture().state().fx.in_place(), None);
    assert!(o.frame(later(20)).declared.is_none());
}

/// CX3-5: a downgrade in the middle of an open mode ends it and gives the input back; the next
/// frame draws none and keeps no hits.
#[test]
fn a_downgrade_mid_open_drops_the_drawing() {
    let mut o = sample();
    let output = o.fixture().output_id();
    o.super_e();
    assert!(o.frame(later(100)).declared.is_some());
    o.fixture().state_mut().policy_given_up();
    assert_eq!(o.phase(), Phase::Inactive);
    assert!(!o.fixture().state().overview_owns_keyboard());
    assert!(o.frame(later(200)).declared.is_none());
    assert!(o.fixture().state().declared_overview_hits(output).is_none());
}

/// The budget's withdrawal of a path the open mode draws with ends it
/// (`End::EffectWithdrawn`); one of another path leaves it open.
#[test]
fn the_budget_s_withdrawal_of_a_drawn_path_ends_the_mode() {
    let mut o = sample();
    o.super_e();
    let _ = o.frame(later(100));
    o.fixture()
        .state_mut()
        .overview_effects_withdrawn(&[Effect::Cube, Effect::Switcher]);
    assert!(o.shown().is_some(), "not its path");
    o.fixture()
        .state_mut()
        .overview_effects_withdrawn(&[Effect::Expo]);
    assert_eq!(o.phase(), Phase::Inactive);
    assert!(o.frame(later(200)).declared.is_none());
}

/// The sample (mode 3's cards chosen by the pointer too, if `hover`) with a third window
/// mapped after the others.
fn three_windows_with(hover: bool) -> Open {
    let mut cards = mode(3);
    cards.body.as_mut().expect("a body").pointer_chooses = hover;
    let mut o = Open::with(vec![mode(1), mode(2), cards, in_place_for_each()], false);
    let toplevel = o.hosted.map_placed(&mut o.client, 700.0, 500.0);
    let c = (o.hosted.fixture.state().windows().iter())
        .map(|(id, _)| id)
        .find(|id| o.windows.iter().all(|(w, _)| w != id))
        .expect("a new window");
    o.windows.push((c, toplevel));
    o
}

/// The sample with a third window mapped after the others.
fn three_windows() -> Open {
    three_windows_with(false)
}

/// The window of item `index` of the open mode's frame evaluated last.
fn frame_window(o: &Open, index: usize) -> WindowId {
    let output = o.hosted.fixture.output_id();
    let open = (o.hosted.fixture.state())
        .open_declared(output)
        .expect("open");
    match open.frame.as_ref().expect("a frame").items[index].id {
        crate::app::overview::modes::ItemId::Window(w) => crate::app::policy::bridge::window(w),
        other => panic!("a window item: {other:?}"),
    }
}

/// Unmaps window `gone` and lets the fixture take it (no frame drawn).
fn unmap(o: &mut Open, gone: WindowId) {
    let toplevel = (o.windows.iter())
        .find(|(id, _)| *id == gone)
        .map(|(_, t)| *t)
        .expect("its toplevel");
    o.client.unmap(toplevel).expect("unmapped");
    o.hosted
        .fixture
        .roundtrip(&mut o.client)
        .expect("a roundtrip");
}

/// The hits are the frame drawn, and so are their items: a window that goes after the frame
/// was drawn, the mode's items gathered again by a key before the next frame, a click on a
/// card as it shows shows that card's window, not the one now at the card's place among the
/// items (JOIN's verifier).
#[test]
fn a_click_shows_the_card_drawn_after_the_items_changed() {
    let mut o = three_windows();
    o.alt_and(KEY_TAB);
    o.step(later(3000));
    let _ = o.frame(later(3000));
    let first = frame_window(&o, 0);
    let clicked = frame_window(&o, 1);
    let p = centre(&o, 1);
    unmap(&mut o, first);
    o.fixture().key_combo(&[KEY_TAB]);
    o.fixture().pointer_at(p.x(), p.y());
    o.fixture().button(BTN_LEFT, true);
    o.fixture().button(BTN_LEFT, false);
    let requests = o.requests();
    let shown: Vec<WindowId> = (requests.iter())
        .filter_map(|r| match r {
            koke_policy::contract::RequestKind::Activate { id, .. } => {
                Some(crate::app::policy::bridge::window(*id))
            }
            _ => None,
        })
        .collect();
    assert_eq!(shown, [clicked], "the card under the pointer: {requests:?}");
}

/// Hover goes by the item drawn under the pointer as well (mode 3's cards chosen by the
/// pointer): after the items changed (a window gone, a key gathering them again) and before a
/// frame, the pointer over a card chooses that card's window.
#[test]
fn hover_chooses_the_card_drawn_after_the_items_changed() {
    let mut o = three_windows_with(true);
    o.alt_and(KEY_TAB);
    o.step(later(3000));
    let _ = o.frame(later(3000));
    let first = frame_window(&o, 0);
    let hovered = frame_window(&o, 1);
    let p = centre(&o, 1);
    unmap(&mut o, first);
    o.fixture().key_combo(&[KEY_TAB]);
    o.fixture().pointer_at(p.x(), p.y());
    let _ = o.frame(later(3100));
    let choice = o.choice().expect("open");
    assert_eq!(frame_window(&o, choice), hovered, "the card hovered");
}

/// The frames drawn after the items changed show the choice on its item: a window before the
/// chosen one goes, and the next frames draw the chosen window's card whole, its value never
/// heading for another card's (the choice follows its item before the frame is evaluated, not
/// after).
#[test]
fn the_frame_after_the_items_changed_shows_the_choice_on_its_item() {
    let mut o = three_windows();
    o.alt_and(KEY_TAB);
    o.step(later(3000));
    let _ = o.frame(later(3000));
    let chosen_index = o.choice().expect("open");
    assert!(chosen_index > 0, "a choice past the first card");
    let chosen = frame_window(&o, chosen_index);
    let first = frame_window(&o, 0);
    unmap(&mut o, first);
    for t in [3100, 3200] {
        let scene = o.frame(later(t));
        let drawn = declared(&scene);
        let whole: Vec<smithay::desktop::Window> = (drawn.nodes.iter())
            .filter(|node| node.tint == [1.0, 1.0, 1.0, 1.0])
            .flat_map(|node| node_windows(&node.content))
            .collect();
        assert_eq!(
            whole,
            [window_of(&o, chosen)],
            "the chosen card whole at {t}"
        );
    }
    let choice = o.choice().expect("open");
    assert_eq!(frame_window(&o, choice), chosen);
}
