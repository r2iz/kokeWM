// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the overview modes on the product path (O4's stage 3; m7-plan 4.6, 4.8). A session's
//! backend retires kokeWM's built-ins (`BuiltIns::Retired`, E4's switch): the config actions
//! and the pointer's entry open the default package's declared modes (a stage-4 host's
//! opening batch, `State::hold_the_default_package`); with no declared mode that answers (the
//! emergency path: nothing copied yet) none opens, each action's key is warned of once and
//! Alt+Tab is the policy's order. Today's Rust modes open only while the built-ins stand in
//! (the tests' fixtures: the parity tool's reference side).
//!
//! The ported L2 tests of today's modes (`tests`, `expo_tests`, `switcher_tests`,
//! `cube::tests`) build their fixtures with [`product`], name the modes by [`EXPO`], [`CUBE`],
//! [`SWITCHER`] and [`FAST_SWITCHER`], and read what a frame draws of a mode, today's or a
//! declared one's, through [`thumbnails`], [`faces`] and [`background`].

use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
};

use koke_geom::{Homography, OutputPhysical, Point};

use super::{Mode, Phase};
use crate::app::State;
use crate::app::declared_copy::source::BuiltIns;
use crate::app::policy::bridge::policy_window;
use crate::config::SwitcherKeys;
use crate::elements::declared::NodeContent;
use crate::elements::scene::{SceneSnapshot, SceneThumbnail};
use crate::input::OutputId;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_E, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_TAB,
};
use crate::testkit::log_capture::{CapturedLog, capture};
use crate::wm::WindowId;

/// The default package's expo (`overview-default`'s mode 1: `Expo.cs`).
pub(crate) const EXPO: Mode = Mode::Declared(1);
/// The default package's cube (mode 2: `Cube.cs`).
pub(crate) const CUBE: Mode = Mode::Declared(2);
/// The default package's switcher (mode 3: `Switcher.cs`).
pub(crate) const SWITCHER: Mode = Mode::Declared(3);
/// The default package's fast switcher (mode 4: `FastSwitcher.cs`).
pub(crate) const FAST_SWITCHER: Mode = Mode::Declared(4);

/// Puts `fixture` on the product path: kokeWM's built-ins retired as a session's backend
/// retires them, and the policy's declared set the default package's (its effects, its
/// Wobbly and its four overview modes, as a stage-4 host's opening batch leaves it).
pub(crate) fn product(fixture: &mut Fixture) {
    let state = fixture.state_mut();
    state.set_built_ins(BuiltIns::Retired);
    state.hold_the_default_package();
}

/// A window's thumbnail as an output's frame draws it: today's expo's or switcher's miniature
/// (`SceneOverview`) or a declared mode's thumbnail node's window.
pub(crate) struct Thumbnail {
    pub(crate) window: WindowId,
    /// Of the output's physical space: the window at rest onto where it is drawn.
    pub(crate) map: Homography<OutputPhysical, OutputPhysical>,
    /// Premultiplied: a brightness `b` at an alpha `a` is `[b·a, b·a, b·a, a]`.
    pub(crate) tint: [f32; 4],
    /// Its thumbnail, once the frame's preparation resolved it.
    #[cfg_attr(
        not(feature = "gpu-tests"),
        expect(dead_code, reason = "the GPU tests read the thumbnails")
    )]
    pub(crate) thumbnail: Option<SceneThumbnail>,
}

impl Thumbnail {
    /// Where the window's physical point (x, y) at rest is drawn.
    pub(crate) fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let [px, py, w] = self.map.homogeneous(Point::new(x, y));
        (px / w, py / w)
    }

    /// How much it shrinks the window across.
    pub(crate) fn scale(&self) -> f64 {
        let (left, _) = self.at(0.0, 0.0);
        let (right, _) = self.at(1.0, 0.0);
        right - left
    }
}

/// The window `window` shows, in `state`.
fn id_of(state: &State, window: &smithay::desktop::Window) -> WindowId {
    (state.windows().iter())
        .find(|(_, record)| record.window() == window)
        .map(|(id, _)| id)
        .expect("a window of the world")
}

/// The thumbnails `scene` draws on `output` (nearest first), today's mode's or a declared
/// one's.
pub(crate) fn thumbnails(state: &State, scene: &SceneSnapshot, output: OutputId) -> Vec<Thumbnail> {
    let out = state.output_frame(output).expect("the output");
    let mut drawn = Vec::new();
    assert!(
        scene.overview.is_none() || state.built_in_modes_stand_in(),
        "a retired Rust mode drew on the product path"
    );
    if let Some(overview) = &scene.overview {
        for m in &overview.windows {
            drawn.push(Thumbnail {
                window: id_of(state, &m.window),
                map: crate::elements::overview::physical_map(&out, m),
                tint: m.tint,
                thumbnail: m.thumbnail.clone(),
            });
        }
    }
    for node in scene.declared.iter().flat_map(|d| &d.nodes) {
        if let NodeContent::Thumbnails { windows, .. } = &node.content {
            for w in windows {
                drawn.push(Thumbnail {
                    window: id_of(state, &w.window),
                    map: crate::elements::overview::picture_map(
                        &out,
                        w.projection.as_ref(),
                        node.map,
                    ),
                    tint: node.tint,
                    thumbnail: (w.picture.as_ref()).and_then(|p| p.thumbnail()).cloned(),
                });
            }
        }
    }
    drawn
}

/// A face as an output's frame draws it: today's cube's or a declared face node's.
pub(crate) struct Face {
    /// Its live windows, front to back.
    pub(crate) windows: Vec<WindowId>,
    /// Of the output's physical space onto it.
    pub(crate) map: Homography<OutputPhysical, OutputPhysical>,
    /// Whether each of its windows is drawn from its raw layer.
    #[cfg_attr(
        not(feature = "gpu-tests"),
        expect(dead_code, reason = "the GPU tests read the layers")
    )]
    pub(crate) layered: Vec<bool>,
}

/// The faces `scene` draws (nearest first), today's cube's or a declared mode's.
pub(crate) fn faces(state: &State, scene: &SceneSnapshot) -> Vec<Face> {
    let mut drawn = Vec::new();
    assert!(
        scene.cube.is_none() || state.built_in_modes_stand_in(),
        "today's retired cube drew on the product path"
    );
    for face in scene.cube.iter().flat_map(|c| &c.faces) {
        drawn.push(Face {
            windows: face
                .windows
                .iter()
                .map(|w| id_of(state, &w.window))
                .collect(),
            map: face.map,
            layered: face.windows.iter().map(|w| w.layer.is_some()).collect(),
        });
    }
    for node in scene.declared.iter().flat_map(|d| &d.nodes) {
        if let NodeContent::Face { windows, .. } = &node.content {
            drawn.push(Face {
                windows: windows.iter().map(|w| id_of(state, &w.window)).collect(),
                map: node.map,
                layered: windows.iter().map(|w| w.layer.is_some()).collect(),
            });
        }
    }
    drawn
}

/// Whether `scene` shows a mode's scene (today's or a declared one's).
pub(crate) fn shows_a_mode(scene: &SceneSnapshot) -> bool {
    scene.overview.is_some() || scene.cube.is_some() || scene.declared.is_some()
}

/// The mode's background over the output in `scene` (RGBA, straight), if it has one.
pub(crate) fn background(scene: &SceneSnapshot) -> Option<[f32; 4]> {
    let cover = (scene.overview.as_ref())
        .and_then(|o| o.backdrop.as_ref())
        .or(scene.cube.as_ref().map(|c| &c.background))
        .or(scene.declared.as_ref().and_then(|d| d.background.as_ref()))?;
    Some(cover.color.components())
}

/// A fixture with the expo's 4x3 grid of groups 1–12 (row by row), three windows (`a` of
/// group 1, which the output shows, `b` of group 2, `c` of group 6), the heavy effects'
/// trial markers bypassed; on the product path or not.
fn desk(on_the_product_path: bool) -> (Fixture, TestClient, [WindowId; 3]) {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    if on_the_product_path {
        product(&mut fixture);
    } else {
        fixture.state_mut().set_built_ins(BuiltIns::Retired);
    }
    let mut client = fixture.connect().expect("a client");
    for _ in 0..3 {
        fixture.map_toplevel(&mut client).expect("a toplevel");
    }
    let mut ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    ids.sort();
    let [a, b, c] = ids[..] else {
        panic!("three windows: {ids:?}");
    };
    let output = PolicyOutputId(fixture.output_id().0);
    let groups = (0..12)
        .map(|i| GroupDecl {
            id: PolicyGroupId(i + 1),
            name: format!("{}", i + 1),
            output: None,
            cell: Some(GridCell {
                column: i % 4,
                row: i / 4,
            }),
        })
        .collect();
    let set = |id, group| Command::SetGroup {
        id: policy_window(id),
        group: Some(PolicyGroupId(group)),
    };
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            set(a, 1),
            set(b, 1),
            set(c, 1),
            Command::ActivateGroup {
                output,
                group: PolicyGroupId(1),
                transition: None,
            },
        ],
        2,
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(640.0, 400.0);
    (fixture, client, [a, b, c])
}

/// The WARNs of `log` that an overview action opened nothing.
fn unanswered(log: &CapturedLog) -> usize {
    (log.at_or_above(tracing::Level::WARN).into_iter())
        .filter(|e| e.message.contains("no overview mode opens"))
        .count()
}

/// Alt+Ctrl and a left press and release.
fn alt_ctrl_click(fixture: &mut Fixture) {
    fixture.key(KEY_LEFTALT, true);
    fixture.key(KEY_LEFTCTRL, true);
    fixture.button(BTN_LEFT, true);
}

fn alt_ctrl_release(fixture: &mut Fixture) {
    fixture.button(BTN_LEFT, false);
    fixture.key(KEY_LEFTCTRL, false);
    fixture.key(KEY_LEFTALT, false);
}

/// m7-plan 4.6, 4.8: on the product path each config action and the pointer's entry open the
/// default package's mode (the entry binding chain), never today's Rust mode; the switcher's
/// default keys are the declared switcher's.
#[test]
fn the_default_package_s_modes_answer_the_actions_on_the_product_path() {
    let (mut fixture, _client, _) = desk(true);
    let output = fixture.output_id();
    assert_eq!(
        fixture.state().switcher_keys_now(),
        SwitcherKeys::Switcher,
        "Alt+Tab is the declared switcher's"
    );
    let ((), log) = capture(|| {
        fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
    });
    assert_eq!(fixture.state().overview_shown(), Some((EXPO, output)));
    assert_eq!(unanswered(&log), 0);
    fixture.state_mut().end_overview(super::End::Lock);

    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_TAB]);
    assert_eq!(fixture.state().overview_shown(), Some((SWITCHER, output)));
    fixture.key_combo(&[KEY_ESC]);
    fixture.key(KEY_LEFTALT, false);
    fixture.state_mut().end_overview(super::End::Lock);

    fixture.key(KEY_LEFTALT, true);
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(
        fixture.state().overview_shown(),
        Some((FAST_SWITCHER, output))
    );
    fixture.key(KEY_LEFTALT, false);
    fixture.state_mut().end_overview(super::End::Lock);

    alt_ctrl_click(&mut fixture);
    assert_eq!(fixture.state().overview_shown(), Some((CUBE, output)));
    alt_ctrl_release(&mut fixture);
    let held = fixture.state().declared_mode_shown();
    assert_eq!(held, Some(koke_policy::contract::OverviewModeId(2)));
}

/// m7-plan 4.8: on the emergency path (built-ins retired, no declared mode: nothing copied
/// yet) no overview mode opens: each action's key is warned of once (the next press is not),
/// the pointer's press is the window's, and Alt+Tab is the policy's order.
#[test]
fn on_the_emergency_path_no_overview_mode_opens_and_each_key_warns_once() {
    let (mut fixture, _client, _) = desk(false);
    assert_eq!(fixture.state().overview_source_name(), "emergency");
    assert_eq!(
        fixture.state().switcher_keys_now(),
        SwitcherKeys::Policy,
        "Alt+Tab is the policy's order"
    );
    let ((), log) = capture(|| {
        for _ in 0..2 {
            fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
        }
    });
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(unanswered(&log), 1, "the expo's key, warned once");

    let ((), log) = capture(|| {
        for _ in 0..2 {
            fixture.key(KEY_LEFTALT, true);
            fixture.key_combo(&[KEY_ESC]);
            fixture.key(KEY_LEFTALT, false);
        }
    });
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(unanswered(&log), 1, "the fast switcher's key, warned once");

    let ((), log) = capture(|| {
        alt_ctrl_click(&mut fixture);
        alt_ctrl_release(&mut fixture);
    });
    assert_eq!(fixture.state().overview_phase(), Phase::Inactive);
    assert_eq!(
        unanswered(&log),
        0,
        "a press is the window's, not warned of"
    );
}

#[test]
fn pad_swipe_opens_the_declared_expo_and_cancel_returns_to_the_desktop() {
    use crate::input::{GestureEvent::*, InputEvent::Gesture};
    for cancelled in [false, true] {
        let (mut fixture, _client, _) = desk(true);
        let config = crate::config::parse(
            "[[input.gestures.bindings]]\nfingers=3\ngesture='swipe-up'\naction='expo'",
        )
        .unwrap();
        fixture.state_mut().use_config(config);
        fixture.inject(Gesture(SwipeBegin {
            fingers: 3,
            time_us: 0,
        }));
        fixture.inject(Gesture(SwipeUpdate {
            delta: Point::new(0., -180.),
            time_us: 60_000,
        }));
        let shown = Some((EXPO, fixture.output_id()));
        assert_eq!(fixture.state().overview_shown(), shown);
        fixture.inject(Gesture(SwipeEnd {
            cancelled,
            time_us: 70_000,
        }));
        let now = crate::app::clock::MonotonicClock;
        use koke_time::Clock;
        let later = now
            .now()
            .checked_add(std::time::Duration::from_secs(2))
            .unwrap();
        let output = fixture.output_id();
        let _ = fixture.state_mut().scene_at(output, later);
        assert_eq!(
            fixture.state().overview_shown(),
            if cancelled { None } else { shown }
        );
    }
}

#[test]
fn pad_pinch_and_hold_are_independently_bindable() {
    use crate::input::{GestureEvent::*, InputEvent::Gesture};
    for (kind, events) in [
        (
            "pinch-out",
            vec![
                PinchBegin {
                    fingers: 4,
                    time_us: 0,
                },
                PinchUpdate {
                    delta: Point::new(0., 0.),
                    scale: 1.6,
                    rotation: 0.,
                    time_us: 45_000,
                },
                PinchEnd {
                    cancelled: false,
                    time_us: 50_000,
                },
            ],
        ),
        (
            "hold",
            vec![
                HoldBegin {
                    fingers: 4,
                    time_us: 0,
                },
                HoldEnd {
                    cancelled: false,
                    time_us: 50_000,
                },
            ],
        ),
    ] {
        let (mut fixture, _client, _) = desk(true);
        let config = crate::config::parse(&format!(
            "[[input.gestures.bindings]]\nfingers=4\ngesture='{kind}'\naction='expo'"
        ))
        .unwrap();
        fixture.state_mut().use_config(config);
        for event in events {
            fixture.inject(Gesture(event));
        }
        assert_eq!(
            fixture.state().overview_shown(),
            Some((EXPO, fixture.output_id()))
        );
    }
}

#[test]
fn pad_group_gesture_starts_cube_and_reset_aborts() {
    use crate::input::{GestureEvent::*, InputEvent};
    let (mut fixture, _client, _) = desk(true);
    let config = crate::config::parse(
        "[[input.gestures.bindings]]\nfingers=3\ngesture='swipe-left'\naction='next-group'",
    )
    .unwrap();
    fixture.state_mut().use_config(config);
    fixture.inject(InputEvent::Gesture(SwipeBegin {
        fingers: 3,
        time_us: 0,
    }));
    fixture.inject(InputEvent::Gesture(SwipeUpdate {
        delta: Point::new(-200., 0.),
        time_us: 100_000,
    }));
    assert_eq!(
        fixture.state().overview_shown(),
        Some((CUBE, fixture.output_id()))
    );
    fixture.inject(InputEvent::PointerReset);
    fixture.inject(InputEvent::Gesture(SwipeEnd {
        cancelled: false,
        time_us: 110_000,
    }));
    assert_eq!(
        fixture.state().windows().shown_group(fixture.output_id()),
        Some(crate::wm::groups::GroupId(1))
    );
}

#[test]
fn pad_group_choice_uses_the_begin_config_and_rejects_late_events_after_lock() {
    use crate::input::{GestureEvent::*, InputEvent::Gesture};
    use crate::wm::groups::GroupId;
    for lock in [true, false] {
        let (mut fixture, _client, _) = desk(true);
        let mut locker = fixture.connect().unwrap();
        let config = crate::config::parse(
            "[[input.gestures.bindings]]\nfingers=3\ngesture='swipe-left'\naction='next-group'",
        )
        .unwrap();
        fixture.state_mut().use_config(config);
        fixture.inject(Gesture(SwipeBegin {
            fingers: 3,
            time_us: 0,
        }));
        fixture
            .state_mut()
            .use_config(crate::config::Config::default());
        fixture.inject(Gesture(SwipeUpdate {
            delta: Point::new(-72., 0.),
            time_us: 40_000,
        }));
        let output = fixture.output_id();
        assert_eq!(fixture.state().overview_shown(), Some((CUBE, output)));
        if lock {
            locker.lock_session().unwrap();
            fixture.roundtrip(&mut locker).unwrap();
            assert!(fixture.state().session_locked());
            assert_eq!(fixture.state().overview_shown(), None);
        }
        fixture.inject(Gesture(SwipeEnd {
            cancelled: false,
            time_us: 45_000,
        }));
        assert_eq!(
            fixture.state().windows().shown_group(output),
            Some(GroupId(if lock { 1 } else { 2 }))
        );
    }
}

#[test]
fn pad_gesture_ignores_another_devices_updates_and_end() {
    use crate::input::{DeviceId, GestureEvent::*, InputEvent};
    use crate::wm::groups::GroupId;
    for unplug in [false, true] {
        let (mut fixture, _client, _) = desk(true);
        let config = crate::config::parse(
            "[[input.gestures.bindings]]\nfingers=3\ngesture='swipe-left'\naction='next-group'",
        )
        .unwrap();
        fixture.state_mut().use_config(config);
        let output = fixture.output_id();
        let (a, b) = (DeviceId(1), DeviceId(2));
        for pad in [a, b] {
            fixture.inject(InputEvent::DeviceGesture(
                pad,
                SwipeBegin {
                    fingers: 3,
                    time_us: 0,
                },
            ));
        }
        fixture.inject(InputEvent::DeviceGesture(
            a,
            SwipeUpdate {
                delta: Point::new(300., 0.),
                time_us: 50_000,
            },
        ));
        fixture.inject(InputEvent::DeviceGesture(
            b,
            SwipeUpdate {
                delta: Point::new(-200., 0.),
                time_us: 100_000,
            },
        ));
        fixture.inject(InputEvent::DeviceGesture(
            a,
            SwipeEnd {
                cancelled: false,
                time_us: 110_000,
            },
        ));
        fixture.inject(InputEvent::DeviceRemoved(a));
        assert_eq!(fixture.state().overview_shown(), Some((CUBE, output)));
        assert_eq!(
            fixture.state().windows().shown_group(output),
            Some(GroupId(1))
        );
        if unplug {
            fixture.inject(InputEvent::DeviceRemoved(b));
        }
        fixture.inject(InputEvent::DeviceGesture(
            b,
            SwipeEnd {
                cancelled: false,
                time_us: 120_000,
            },
        ));
        assert_eq!(
            fixture.state().windows().shown_group(output),
            Some(GroupId(if unplug { 1 } else { 2 }))
        );
    }
}
