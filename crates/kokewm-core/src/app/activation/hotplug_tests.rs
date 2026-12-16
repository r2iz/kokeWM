// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7 dog1 HOTPLUG, the user's Note 1; m7 dog2, the homes): activations around an unplug
//! and a replug of a monitor. A window kokeWM moved off the monitor that went keeps the
//! group of the monitor that went (a stray group, which hides no window) and its home, also
//! when the user drags it on the output it went to; choosing it and a window of that output
//! in turn does not switch the output's group, and once the monitor is back the policy
//! brings the window home. A window of the monitor's group the policy put on the other
//! output after the replug is hidden there by its group; choosing it, then a window of that
//! output, then it again through the switcher does not switch the output's group back and
//! forth (ADR-022 7.1's dated row): the window joins the group the output shows.

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Size};
use koke_policy::contract::{
    self, ChangeReason, Command, Event, GridCell, GroupDecl, GroupId, PolicyOutputId,
    PolicyWindowId,
};
use smithay::output::{Output, PhysicalProperties, Subpixel};

use crate::app::policy::bridge::Effect;
use crate::fx::{EffectKind, TransitionDefaults, TransitionSpec, Trigger};
use crate::input::OutputId;
use crate::output::configure::HeadId;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTALT, KEY_LEFTMETA, KEY_TAB};
use crate::wm::WindowId;
use crate::wm::groups::GroupId as WmGroupId;
use crate::wm::ops::WmOp;

fn policy_window(id: WindowId) -> PolicyWindowId {
    let (index, generation) = id.parts();
    PolicyWindowId { index, generation }
}

fn rect(x: f64, y: f64, size: Size<f64, GlobalLogical>) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), size).expect("a rect")
}

/// Group switches slide over 300 ms; the rest is at once.
fn sliding() -> TransitionDefaults {
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::GroupSwitch,
        Some(TransitionSpec {
            effect: EffectKind::Slide,
            duration: Duration::from_millis(300),
            curve: Curve::wf_linear(),
            params: None,
        }),
    );
    defaults
}

fn group_on(id: u32, connector: &str) -> GroupDecl {
    GroupDecl {
        id: GroupId(id),
        name: format!("{id}"),
        output: Some(contract::HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: connector.into(),
        }),
        cell: Some(GridCell { column: 0, row: 0 }),
    }
}

/// The desk of Note 1: two windows of one client, `moved` on the left output in its group 1
/// and `native` on the right one in its group 3, each output showing its group (group
/// switches slide), the default package's modes (its Alt+Tab switcher, as the user runs it);
/// then the left output is unplugged and `moved` goes onto the right one.
struct Unplugged {
    fixture: Fixture,
    client: TestClient,
    moved: WindowId,
    native: WindowId,
    left: OutputId,
    right: OutputId,
    right_x: f64,
    left_frame: OutputFrame,
}

impl Unplugged {
    fn new() -> Self {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        fixture.bypass_trial_markers();
        crate::app::overview::product_tests::product(&mut fixture);
        let mut client = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
        let [moved, native] = ids[..] else {
            panic!("two windows");
        };
        let [left, right] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        let right_x = fixture
            .state()
            .output_frame(right)
            .expect("a frame")
            .logical_rect()
            .to_f64()
            .left();
        for (id, x) in [(moved, 100.0), (native, right_x + 300.0)] {
            let size = fixture.state().windows().rect(id).expect("placed").size();
            fixture
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Place(id, rect(x, 100.0, size))));
        }
        fixture.state_mut().apply_commands(
            vec![
                Command::DeclareGroups(vec![group_on(1, "fixture-1"), group_on(3, "fixture-2")]),
                Command::SetGroup {
                    id: policy_window(moved),
                    group: Some(GroupId(1)),
                },
                Command::SetGroup {
                    id: policy_window(native),
                    group: Some(GroupId(3)),
                },
                Command::ActivateGroup {
                    output: PolicyOutputId(left.0),
                    group: GroupId(1),
                    transition: None,
                },
                Command::ActivateGroup {
                    output: PolicyOutputId(right.0),
                    group: GroupId(3),
                    transition: None,
                },
            ],
            2,
        );
        fixture.state_mut().set_transition_defaults(sliding());
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let left_frame = fixture.state().output_frame(left).expect("its frame");
        fixture.remove_output(left);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let windows = fixture.state().windows();
        assert_eq!(windows.output_of(moved), Some(right), "moved off");
        assert!(windows.is_shown(moved), "a stray group shows");
        assert!(windows.home(moved).is_some());
        Self {
            fixture,
            client,
            moved,
            native,
            left,
            right,
            right_x,
            left_frame,
        }
    }

    /// The user drags `moved` with Super by (40, 30) on the right output.
    fn drag_moved(&mut self) {
        let at = self
            .fixture
            .state()
            .windows()
            .rect(self.moved)
            .expect("placed");
        let from = (at.left() + 20.0, at.top() + 20.0);
        self.fixture.key(KEY_LEFTMETA, true);
        self.fixture.pointer_at(from.0, from.1);
        self.fixture.button(BTN_LEFT, true);
        self.fixture.key(KEY_LEFTMETA, false);
        self.fixture.pointer_at(from.0 + 40.0, from.1 + 30.0);
        self.fixture.button(BTN_LEFT, false);
        self.roundtrip();
    }

    /// The left monitor comes back, as a new output.
    fn replug_left(&mut self) {
        let monitor = Output::new(
            "fixture-1".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "fixture".into(),
                serial_number: String::new(),
            },
        );
        let frame = self.left_frame;
        self.left = self
            .fixture
            .state_mut()
            .add_output(monitor, frame, HeadId(0));
        self.roundtrip();
    }

    fn roundtrip(&mut self) {
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    /// Alt+Tab (the default package's switcher) four times with the pointer on the right
    /// output: the right output keeps showing group 3 (no slide) each time. Returns the
    /// windows focused after each.
    fn alt_tab_four_times(&mut self) -> Vec<Option<WindowId>> {
        self.fixture.pointer_at(self.right_x + 600.0, 600.0);
        let mut focused = Vec::new();
        for _ in 0..4 {
            self.fixture.key(KEY_LEFTALT, true);
            self.fixture.key_combo(&[KEY_TAB]);
            self.fixture.key(KEY_LEFTALT, false);
            self.roundtrip();
            let right = self.right;
            let state = self.fixture.state_mut();
            assert_eq!(
                state.windows().shown_group(right),
                Some(WmGroupId(3)),
                "the right output keeps its group"
            );
            assert_eq!(state.fx_mut().slide_started(right), None, "no slide");
            focused.push(state.windows().focus());
        }
        assert!(focused.contains(&Some(self.moved)), "{focused:?}");
        assert!(focused.contains(&Some(self.native)), "{focused:?}");
        assert!(
            focused.windows(2).all(|pair| pair[0] != pair[1]),
            "alternately: {focused:?}"
        );
        focused
    }
}

/// m7 dog2 (Note 1 does not come back, with the homes): while the left monitor is away, the
/// window moved off it, dragged on the right output, keeps its home and its (stray) group;
/// choosing it and the right output's own window in turn never switches the right output's
/// group; when the left monitor comes back, the policy brings the window home, where its
/// group shows.
#[test]
fn choosing_a_moved_window_and_a_native_one_while_the_monitor_is_away_keeps_the_group() {
    let mut desk = Unplugged::new();
    desk.drag_moved();
    let moved = desk.moved;
    assert!(
        desk.fixture.state().windows().home(moved).is_some(),
        "a drag on the output it went to keeps the home"
    );

    desk.alt_tab_four_times();
    let windows = desk.fixture.state().windows();
    assert_eq!(windows.group(moved), Some(WmGroupId(1)), "its own group");
    assert!(windows.is_shown(moved) && windows.is_shown(desk.native));

    desk.replug_left();
    let windows = desk.fixture.state().windows();
    assert_eq!(windows.output_of(moved), Some(desk.left), "home");
    assert_eq!(windows.home(moved), None);
    assert_eq!(windows.shown_group(desk.left), Some(WmGroupId(1)));
    assert!(windows.is_shown(moved));
    assert_eq!(windows.shown_group(desk.right), Some(WmGroupId(3)));
}

/// Note 1 after a replug: the policy put the window of the left monitor's group on the right
/// output (a place onto another output), where its group hides it. Alt+Tab between it and the
/// right output's own window, four times: the right output keeps showing its group (no
/// slide), the moved window joins that group (the policy is told), and each choice is
/// focused.
#[test]
fn choosing_a_moved_window_after_a_replug_keeps_its_outputs_group() {
    let mut desk = Unplugged::new();
    desk.replug_left();
    let moved = desk.moved;
    assert_eq!(
        desk.fixture.state().windows().output_of(moved),
        Some(desk.left),
        "home"
    );
    let size = desk
        .fixture
        .state()
        .windows()
        .rect(moved)
        .expect("placed")
        .size();
    let onto_right = rect(desk.right_x + 100.0, 100.0, size);
    desk.fixture.state_mut().apply_commands(
        vec![Command::Place {
            id: policy_window(moved),
            rect: contract::Rect {
                x: onto_right.left(),
                y: onto_right.top(),
                width: onto_right.width(),
                height: onto_right.height(),
            },
            transition: None,
        }],
        2,
    );
    desk.roundtrip();
    let windows = desk.fixture.state().windows();
    assert_eq!(windows.output_of(moved), Some(desk.right), "placed there");
    assert!(!windows.is_shown(moved), "its group is its monitor's");
    assert_eq!(windows.shown_group(desk.right), Some(WmGroupId(3)));
    let told_before = desk.fixture.state().policy_events().len();

    desk.alt_tab_four_times();
    let windows = desk.fixture.state().windows();
    assert_eq!(windows.group(moved), Some(WmGroupId(3)), "it joined");
    assert!(windows.is_shown(moved) && windows.is_shown(desk.native));
    let joined = desk.fixture.state().policy_events()[told_before..]
        .iter()
        .any(|event| {
            matches!(
                event,
                Event::WindowChanged {
                    info,
                    reason: ChangeReason::Client,
                    ..
                } if info.id == policy_window(moved) && info.group == Some(GroupId(3))
            )
        });
    assert!(joined, "the policy is told");
}
